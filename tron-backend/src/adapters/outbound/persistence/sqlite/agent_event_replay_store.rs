//! AG-UI frames and delivery diagnostics of live streams. The journal is a
//! bounded in-memory registry only: history reload after a restart comes from
//! the Framework `HistoryService`, never from a replay table.
use crate::{
    application::agent::{
        AgentAguiReplayStore, CanonicalRuntimeEvent, FrameworkHost,
        agui_translate::{
            translate_agui_event, translate_native_agui_event, translate_protocol_events,
        },
        protocol_event_identity,
    },
    domain::agent::{AgentAguiEvent, AgentAguiProtocolEvent},
    shared::event_bus::{BusEvent, EventSink},
};
use eliteforge_agent_core as fw;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex, OnceLock},
};

/// Frames kept across every stream before the oldest ones are evicted.
const MAX_FRAMES: usize = 32_768;
/// Failure diagnostics kept per process, mirroring the former durable registry.
const MAX_FAILURES: usize = 1024;
const FAILURE_DETAIL_CHARS: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Category {
    Audit,
    Protocol,
}

struct Journal {
    /// Frames per stream and category, in arrival order.
    frames: HashMap<(String, Category), VecDeque<(String, Frame)>>,
    /// Global arrival order of the stored frames, for eviction.
    order: VecDeque<(String, Category)>,
    total: usize,
    failures: BTreeMap<String, String>,
}
#[derive(Clone)]
enum Frame {
    Audit(AgentAguiEvent),
    Protocol(AgentAguiProtocolEvent),
}
impl Journal {
    fn push(&mut self, key: &str, category: Category, identity: String, frame: Frame) {
        let entry = self
            .frames
            .entry((key.to_owned(), category))
            .or_default();
        // A repeated delivery identity replaces its earlier frame.
        if let Some(index) = entry.iter().position(|(stored, _)| *stored == identity) {
            entry[index] = (identity, frame);
            return;
        }
        entry.push_back((identity, frame));
        self.order.push_back((key.to_owned(), category));
        self.total += 1;
        while self.total > MAX_FRAMES {
            let Some((oldest_key, oldest_category)) = self.order.pop_front() else {
                break;
            };
            if let Some(frames) = self.frames.get_mut(&(oldest_key, oldest_category))
                && frames.pop_front().is_some()
            {
                self.total -= 1;
            }
        }
    }
    fn frames(&self, key: &str, category: Category) -> Vec<Frame> {
        self.frames
            .get(&(key.to_owned(), category))
            .map(|frames| frames.iter().map(|(_, frame)| frame.clone()).collect())
            .unwrap_or_default()
    }
}

/// Bound Framework services: run liveness for unfinished-run diagnostics and
/// the in-process registry for runs that have not reached storage yet.
struct Storage {
    framework: eliteforge_agent_framework::Framework,
    native_run_active: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

pub struct InMemoryAgentEventReplayStore {
    storage: OnceLock<Storage>,
    journal: Arc<Mutex<Journal>>,
}

impl Default for InMemoryAgentEventReplayStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryAgentEventReplayStore {
    pub fn new() -> Self {
        Self {
            storage: OnceLock::new(),
            journal: Arc::new(Mutex::new(Journal {
                frames: HashMap::new(),
                order: VecDeque::new(),
                total: 0,
                failures: BTreeMap::new(),
            })),
        }
    }
    /// Retained for callers that built the former SQLite store from a path;
    /// the journal needs no database.
    pub fn connect(_path: &str) -> Result<Self, String> {
        Ok(Self::new())
    }
    pub fn bind_framework(&self, host: &FrameworkHost) -> Result<(), String> {
        let framework = crate::adapters::outbound::persistence::sqlite::framework_storage::blocking(
            host.storage_framework(),
        )
        .map_err(|error| error.to_string())?;
        self.storage
            .set(Storage {
                framework,
                native_run_active: host.native_run_observer(),
            })
            .map_err(|_| "replay storage already bound".to_owned())
    }
    fn storage(&self) -> Result<&Storage, String> {
        self.storage
            .get()
            .ok_or_else(|| "Framework presentation storage is not bound".into())
    }
    fn with_journal<T>(&self, operation: impl FnOnce(&mut Journal) -> T) -> T {
        operation(
            &mut self
                .journal
                .lock()
                .unwrap_or_else(|error| error.into_inner()),
        )
    }
    fn push(&self, key: &str, category: Category, identity: String, frame: Frame) {
        self.with_journal(|journal| journal.push(key, category, identity, frame));
    }
    fn persist(&self, event: &BusEvent) -> Result<(), String> {
        let Some(key) = event.stream_key() else {
            return Ok(());
        };
        let identity = event.event_id.as_decimal_string();
        if let Some(frame) = translate_agui_event(key, event) {
            self.push(
                key,
                Category::Audit,
                identity.clone(),
                Frame::Audit(frame),
            );
        }
        for (index, frame) in translate_protocol_events(key, event).into_iter().enumerate() {
            self.push(
                key,
                Category::Protocol,
                format!("{identity}/{index}"),
                Frame::Protocol(frame),
            );
        }
        Ok(())
    }
    fn audit_frames(&self, key: &str) -> Vec<AgentAguiEvent> {
        self.with_journal(|journal| journal.frames(key, Category::Audit))
            .into_iter()
            .filter_map(|frame| match frame {
                Frame::Audit(event) => Some(event),
                Frame::Protocol(_) => None,
            })
            .collect()
    }
    fn protocol_frames(&self, key: &str) -> Vec<AgentAguiProtocolEvent> {
        self.with_journal(|journal| journal.frames(key, Category::Protocol))
            .into_iter()
            .filter_map(|frame| match frame {
                Frame::Protocol(event) => Some(event),
                Frame::Audit(_) => None,
            })
            .collect()
    }
    /// Executions of `key` that announced a start without a terminal frame and
    /// are no longer live anywhere: their presentation is incomplete.
    async fn unfinished_presentation(
        &self,
        storage: &Storage,
        key: &str,
    ) -> Option<String> {
        let frames = self.protocol_frames(key);
        let mut unfinished = BTreeMap::<String, String>::new();
        for frame in &frames {
            let execution = frame.data["metadata"]["framework"]["executionId"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            if execution.is_empty() {
                continue;
            }
            match frame.sse_event.as_str() {
                "RUN_STARTED" => {
                    let run = frame.data["metadata"]["framework"]["runId"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    unfinished.insert(execution, run);
                }
                "RUN_FINISHED" | "RUN_ERROR" => {
                    unfinished.remove(&execution);
                }
                _ => {}
            }
        }
        for run in unfinished.values() {
            if (storage.native_run_active)(run) {
                continue;
            }
            let Ok(id) = fw::RunId::parse_str(run) else {
                return Some("native execution has no terminal presentation event".into());
            };
            // A run the registry no longer holds may still own a live lease.
            let live = match storage.framework.runs() {
                Ok(runs) => match runs.get(id).await {
                    Ok(run) => run.status == fw::ManagedRunStatus::Running
                        && run.lease_until_ms > fw::lifecycle_time_ms(),
                    Err(_) => false,
                },
                Err(_) => true,
            };
            if !live {
                return Some("native execution has no terminal presentation event".into());
            }
        }
        None
    }
}
impl AgentAguiReplayStore for InMemoryAgentEventReplayStore {
    fn append_protocol_event(
        &self,
        key: &str,
        event: AgentAguiProtocolEvent,
    ) -> Result<(), String> {
        let identity =
            protocol_event_identity(&event).unwrap_or_else(|| fw::RunId::new_v4().to_string());
        self.push(key, Category::Protocol, identity.clone(), Frame::Protocol(event.clone()));
        if let Some(audit) = translate_native_agui_event(key, &event) {
            self.push(key, Category::Audit, identity, Frame::Audit(audit));
        }
        Ok(())
    }
    fn record_delivery_failure(&self, key: &str, detail: &str) {
        self.with_journal(|journal| {
            let key = if journal.failures.len() >= MAX_FAILURES && !journal.failures.contains_key(key) {
                ""
            } else {
                key
            };
            journal
                .failures
                .entry(key.into())
                .or_insert_with(|| detail.chars().take(FAILURE_DETAIL_CHARS).collect());
        });
    }
    fn replay_failure(&self, key: &str) -> Option<String> {
        let remembered = self.with_journal(|journal| {
            journal
                .failures
                .get(key)
                .or_else(|| journal.failures.get(""))
                .cloned()
        });
        if remembered.is_some() {
            return remembered;
        }
        let storage = self.storage();
        let storage = match storage {
            Ok(storage) => storage,
            Err(error) => return Some(error),
        };
        crate::adapters::outbound::persistence::sqlite::framework_storage::blocking(
            self.unfinished_presentation(storage, key),
        )
    }

    fn replay_agui_events(&self, key: &str) -> Result<Vec<AgentAguiEvent>, String> {
        self.storage()?;
        Ok(self.audit_frames(key))
    }
    fn replay_protocol_events(&self, key: &str) -> Result<Vec<AgentAguiProtocolEvent>, String> {
        self.storage()?;
        Ok(self.protocol_frames(key))
    }
}
impl EventSink for InMemoryAgentEventReplayStore {
    fn name(&self) -> &'static str {
        "framework_agui_replay"
    }
    fn accepts(&self, event: &BusEvent) -> bool {
        event.stream_key().is_some()
            && CanonicalRuntimeEvent::from_bus_event_name(&event.event_name).is_some()
            && !matches!(
                event.event_name.as_str(),
                "agent.reasoning.delta"
                    | "agent.reasoning.raw_delta"
                    | "agent.output.delta"
                    | "agent.tool.activity"
            )
    }
    fn delivery_failed(&self, event: &BusEvent, detail: &str) {
        if let Some(key) = event.stream_key() {
            self.record_delivery_failure(key, detail);
        }
    }
    fn delivery_rejected(&self, key: &str, detail: &str) {
        self.record_delivery_failure(key, detail);
    }
    fn handle(&self, event: Arc<BusEvent>) {
        if let Err(error) = self.persist(&event)
            && let Some(key) = event.stream_key()
        {
            self.record_delivery_failure(key, &error);
        }
    }
}
