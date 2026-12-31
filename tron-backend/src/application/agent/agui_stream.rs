use std::{
    collections::{BTreeSet, HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use tokio::sync::Notify;

use serde_json::Value;

use crate::{
    domain::agent::{
        AgentAguiEvent, AgentAguiEventSnapshot, AgentAguiProtocolEvent, AgentAguiStreamState,
    },
    shared::event_bus::AguiEventSink,
};

use super::agui_translate::{translate_agui_event, translate_protocol_events};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentAguiStreamError {
    StreamKeyRequired,
    ReplayReadFailed(String),
    ReplayWriteFailed(String),
    ReplayIncomplete(String),
}

pub trait AgentAguiReplayStore: Send + Sync {
    fn append_protocol_event(
        &self,
        stream_key: &str,
        event: AgentAguiProtocolEvent,
    ) -> Result<(), String>;

    /// Nonblocking delivery diagnostics; no database I/O on the bus publication path.
    fn record_delivery_failure(&self, _stream_key: &str, _detail: &str) {}

    fn replay_failure(&self, _stream_key: &str) -> Option<String> {
        None
    }

    fn replay_agui_events(&self, stream_key: &str) -> Result<Vec<AgentAguiEvent>, String>;

    fn replay_protocol_events(
        &self,
        stream_key: &str,
    ) -> Result<Vec<AgentAguiProtocolEvent>, String>;
}

#[derive(Clone, Debug)]
pub(crate) struct ProtocolFrameMeta {
    pub(crate) event_id: Option<String>,
    pub(crate) run_id: Option<String>,
    pub(crate) parent_product_run_code: Option<String>,
    pub(crate) framework_run_id: Option<String>,
    pub(crate) subagent_run_id: Option<String>,
    pub(crate) is_native_terminal: bool,
}

#[derive(Debug)]
pub(crate) struct SharedProtocolFrame {
    pub(crate) sequence: u64,
    pub(crate) sse_event: Arc<str>,
    pub(crate) encoded_json: Arc<str>,
    pub(crate) bytes: usize,
    pub(crate) meta: ProtocolFrameMeta,
    pub(crate) boundary_data: Option<Arc<Value>>,
}

impl SharedProtocolFrame {
    pub(crate) fn to_protocol_event(&self) -> AgentAguiProtocolEvent {
        let data = match &self.boundary_data {
            Some(value) => value.as_ref().clone(),
            None => serde_json::from_str(&self.encoded_json).unwrap_or(Value::Null),
        };
        AgentAguiProtocolEvent {
            sse_event: self.sse_event.as_ref().to_owned(),
            data,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OversizedDrop {
    pub(crate) sequence: u64,
    pub(crate) meta: ProtocolFrameMeta,
}

pub(crate) struct ProtocolFrameReadBatch {
    pub(crate) frames: Vec<Arc<SharedProtocolFrame>>,
    pub(crate) next_cursor: Option<u64>,
    pub(crate) evicted_gap: bool,
    pub(crate) oversized_drops: Vec<OversizedDrop>,
}

#[derive(Clone)]
pub struct AgentAguiStreamService {
    sink: Arc<AguiEventSink>,
    replay_store: Option<Arc<dyn AgentAguiReplayStore>>,
    transient_protocol: bool,
    protocol_buffer: Arc<Mutex<ProtocolBuffer>>,
}

struct SessionProtocolBuffer {
    frames: VecDeque<Arc<SharedProtocolFrame>>,
    bytes: usize,
    evicted_through_seq: u64,
    oversized_drops: VecDeque<OversizedDrop>,
    notify: Arc<Notify>,
    watchers: usize,
    last_touched: Instant,
}

impl SessionProtocolBuffer {
    fn new(now: Instant) -> Self {
        Self {
            frames: VecDeque::new(),
            bytes: 0,
            evicted_through_seq: 0,
            oversized_drops: VecDeque::new(),
            notify: Arc::new(Notify::new()),
            watchers: 0,
            last_touched: now,
        }
    }
}

struct ProtocolBuffer {
    sessions: HashMap<String, SessionProtocolBuffer>,
    global_order: VecDeque<(u64, String)>,
    total_bytes: usize,
    total_frames: usize,
    next_sequence: u64,
    idle_ttl: Duration,
}

impl ProtocolBuffer {
    fn new(idle_ttl: Duration) -> Self {
        // Sequences start at 1 so `cursor.unwrap_or(0)` reads the full tail.
        Self {
            sessions: HashMap::new(),
            global_order: VecDeque::new(),
            total_bytes: 0,
            total_frames: 0,
            next_sequence: 1,
            idle_ttl,
        }
    }

    fn ensure_session_mut(&mut self, stream_key: &str, now: Instant) -> &mut SessionProtocolBuffer {
        self.sessions
            .entry(stream_key.to_owned())
            .or_insert_with(|| SessionProtocolBuffer::new(now))
    }

    fn cleanup_idle(&mut self, now: Instant) {
        self.sessions.retain(|_, session| {
            !(session.frames.is_empty()
                && session.watchers == 0
                && now.duration_since(session.last_touched) >= self.idle_ttl)
        });
    }

    fn record_oversized_drop(
        &mut self,
        stream_key: &str,
        sequence: u64,
        meta: ProtocolFrameMeta,
        now: Instant,
    ) -> Arc<Notify> {
        let session = self.ensure_session_mut(stream_key, now);
        session.last_touched = now;
        if session.oversized_drops.len() >= MAX_OVERSIZED_DROP_HISTORY {
            session.oversized_drops.pop_front();
        }
        session
            .oversized_drops
            .push_back(OversizedDrop { sequence, meta });
        session.notify.clone()
    }

    fn push_event(
        &mut self,
        stream_key: String,
        mut event: AgentAguiProtocolEvent,
    ) -> (bool, Option<Arc<Notify>>) {
        project_product_visibility(&mut event.data);
        let meta = extract_frame_meta(&event.sse_event, &event.data);
        let now = Instant::now();
        self.cleanup_idle(now);
        let seq = self.next_sequence;
        self.next_sequence += 1;
        let Ok(encoded_json) = serde_json::to_string(&event.data) else {
            return (
                true,
                Some(self.record_oversized_drop(&stream_key, seq, meta, now)),
            );
        };
        let bytes = encoded_json
            .len()
            .saturating_add(event.sse_event.len())
            .saturating_add(stream_key.len());
        if bytes > MAX_PROTOCOL_BUFFER_BYTES {
            return (
                true,
                Some(self.record_oversized_drop(&stream_key, seq, meta, now)),
            );
        }
        while self.total_bytes.saturating_add(bytes) > MAX_PROTOCOL_BUFFER_BYTES
            || self.total_frames >= MAX_PROTOCOL_BUFFER_FRAMES
        {
            let Some((evict_seq, evict_key)) = self.global_order.pop_front() else {
                break;
            };
            if let Some(evicted_session) = self.sessions.get_mut(&evict_key)
                && evicted_session
                    .frames
                    .front()
                    .is_some_and(|frame| frame.sequence == evict_seq)
                && let Some(frame) = evicted_session.frames.pop_front()
            {
                self.total_bytes = self.total_bytes.saturating_sub(frame.bytes);
                self.total_frames = self.total_frames.saturating_sub(1);
                evicted_session.bytes = evicted_session.bytes.saturating_sub(frame.bytes);
                evicted_session.evicted_through_seq =
                    evicted_session.evicted_through_seq.max(evict_seq);
            }
        }
        let needs_boundary_data = matches!(
            event.sse_event.as_str(),
            "RUN_STARTED" | "RUN_ERROR" | "RUN_FINISHED"
        );
        let boundary_data = needs_boundary_data.then(|| Arc::new(event.data));
        let frame = Arc::new(SharedProtocolFrame {
            sequence: seq,
            sse_event: Arc::from(event.sse_event),
            encoded_json: Arc::from(encoded_json),
            bytes,
            meta,
            boundary_data,
        });
        let notify = {
            let session = self.ensure_session_mut(&stream_key, now);
            session.last_touched = now;
            session.bytes = session.bytes.saturating_add(bytes);
            session.frames.push_back(frame);
            session.notify.clone()
        };
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.total_frames = self.total_frames.saturating_add(1);
        self.global_order.push_back((seq, stream_key));
        (false, Some(notify))
    }
}

const MAX_PROTOCOL_BUFFER_BYTES: usize = 32 * 1024 * 1024;
const MAX_PROTOCOL_BUFFER_FRAMES: usize = 32768;
const MAX_OVERSIZED_DROP_HISTORY: usize = 64;

pub(crate) struct AgentAguiStreamWatch {
    service: AgentAguiStreamService,
    stream_key: String,
}

impl Drop for AgentAguiStreamWatch {
    fn drop(&mut self) {
        let _ = self.service.deactivate(&self.stream_key);
    }
}

impl AgentAguiStreamService {
    pub fn new(sink: Arc<AguiEventSink>) -> Self {
        let protocol_buffer = Arc::new(Mutex::new(ProtocolBuffer::new(sink.stream_idle_ttl())));
        let service = Self {
            sink,
            replay_store: None,
            transient_protocol: true,
            protocol_buffer,
        };
        service.install_bus_listener();
        service
    }

    pub fn with_replay_store(
        sink: Arc<AguiEventSink>,
        replay_store: Arc<dyn AgentAguiReplayStore>,
    ) -> Self {
        let protocol_buffer = Arc::new(Mutex::new(ProtocolBuffer::new(sink.stream_idle_ttl())));
        let service = Self {
            sink,
            replay_store: Some(replay_store),
            transient_protocol: false,
            protocol_buffer,
        };
        service.install_bus_listener();
        service
    }
    /// Ordinary chat uses bounded in-memory reconnect evidence. Permanent
    /// protocol replay is an explicit debugging mode, separate from history.
    pub fn with_transient_protocol(mut self) -> Self {
        self.transient_protocol = true;
        self.install_bus_listener();
        self
    }
    pub(crate) fn records_transient_protocol(&self) -> bool {
        self.transient_protocol
    }

    fn install_bus_listener(&self) {
        let buffer_weak = Arc::downgrade(&self.protocol_buffer);
        let replay_store = self.replay_store.clone();
        let transient_protocol = self.transient_protocol;
        self.sink
            .set_listener(Arc::new(move |stream_key, bus_event| {
                let translated = translate_protocol_events(stream_key, bus_event);
                if translated.is_empty() {
                    return;
                }
                let Some(buffer) = buffer_weak.upgrade() else {
                    return;
                };
                if transient_protocol {
                    let mut notify_target = None;
                    let mut oversized = false;
                    {
                        let mut guard = buffer.lock().unwrap_or_else(|e| e.into_inner());
                        for event in translated {
                            let (dropped_oversized, notify) =
                                guard.push_event(stream_key.to_owned(), event);
                            oversized |= dropped_oversized;
                            if notify.is_some() {
                                notify_target = notify;
                            }
                        }
                    }
                    if oversized && let Some(store) = &replay_store {
                        store.record_delivery_failure(
                            stream_key,
                            "protocol frame exceeds replay buffer capacity",
                        );
                    }
                    if let Some(notify) = notify_target {
                        notify.notify_waiters();
                    }
                } else {
                    let notify_target = {
                        let guard = buffer.lock().unwrap_or_else(|e| e.into_inner());
                        guard
                            .sessions
                            .get(stream_key)
                            .map(|session| session.notify.clone())
                    };
                    if let Some(notify) = notify_target {
                        notify.notify_waiters();
                    }
                }
            }));
    }

    pub(crate) fn session_notify(
        &self,
        stream_key: &str,
    ) -> Result<Arc<Notify>, AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        let now = Instant::now();
        let mut buffer = self
            .protocol_buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        buffer.cleanup_idle(now);
        let session = buffer.ensure_session_mut(&stream_key, now);
        session.last_touched = now;
        Ok(session.notify.clone())
    }

    pub(crate) fn latest_protocol_cursor(&self, stream_key: &str) -> Option<u64> {
        let stream_key = normalized_stream_key(stream_key).ok()?;
        let buffer = self
            .protocol_buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let session = buffer.sessions.get(&stream_key)?;
        let last_frame = session
            .frames
            .back()
            .map(|frame| frame.sequence)
            .unwrap_or(0);
        let last_drop = session
            .oversized_drops
            .back()
            .map(|drop| drop.sequence)
            .unwrap_or(0);
        Some(last_frame.max(last_drop).max(session.evicted_through_seq))
    }

    pub(crate) fn watch(&self, stream_key: &str) -> Option<AgentAguiStreamWatch> {
        self.activate(stream_key).ok()?;
        Some(AgentAguiStreamWatch {
            service: self.clone(),
            stream_key: stream_key.to_owned(),
        })
    }

    pub fn activate(&self, stream_key: &str) -> Result<AgentAguiStreamState, AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        self.sink.activate_stream(stream_key.clone());
        {
            let now = Instant::now();
            let mut buffer = self
                .protocol_buffer
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            buffer.cleanup_idle(now);
            let session = buffer.ensure_session_mut(&stream_key, now);
            session.watchers += 1;
            session.last_touched = now;
        }
        Ok(self.state(stream_key))
    }

    pub fn deactivate(
        &self,
        stream_key: &str,
    ) -> Result<AgentAguiStreamState, AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        self.sink.deactivate_stream(&stream_key);
        {
            let now = Instant::now();
            let mut buffer = self
                .protocol_buffer
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(session) = buffer.sessions.get_mut(&stream_key) {
                session.watchers = session.watchers.saturating_sub(1);
                session.last_touched = now;
            }
            buffer.cleanup_idle(now);
        }
        Ok(self.state(stream_key))
    }

    pub fn events(&self, stream_key: &str) -> Result<AgentAguiEventSnapshot, AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        let snapshot = self.sink.snapshot();
        let memory_events = self
            .sink
            .replay(&stream_key)
            .into_iter()
            .filter_map(|event| translate_agui_event(&stream_key, &event))
            .collect::<Vec<_>>();
        let stored_events = match &self.replay_store {
            Some(store) => store
                .replay_agui_events(&stream_key)
                .map_err(AgentAguiStreamError::ReplayReadFailed)?,
            None => Vec::new(),
        };
        let events = merge_agui_events(stored_events, memory_events);
        let replay_incomplete = self.ensure_complete(&stream_key).is_err();
        Ok(AgentAguiEventSnapshot {
            replay_incomplete,
            stream_key,
            active_streams: snapshot.active_streams,
            total_streams: snapshot.total_streams,
            events,
        })
    }

    /// Filtered view for live history projection: skips JSON decoding for
    /// non-text frames while in transient buffer mode.
    pub fn live_assistant_text_events(
        &self,
        stream_key: &str,
    ) -> Result<Vec<AgentAguiProtocolEvent>, AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        if self.transient_protocol {
            let frames = {
                let buffer = self
                    .protocol_buffer
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                buffer
                    .sessions
                    .get(&stream_key)
                    .map(|session| {
                        session
                            .frames
                            .iter()
                            .filter(|frame| {
                                matches!(
                                    frame.sse_event.as_ref(),
                                    "TEXT_MESSAGE_START" | "TEXT_MESSAGE_CONTENT"
                                )
                            })
                            .cloned()
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            };
            return Ok(frames
                .into_iter()
                .map(|frame| frame.to_protocol_event())
                .collect());
        }
        Ok(self
            .protocol_events(&stream_key)?
            .into_iter()
            .filter(|event| {
                matches!(
                    event.sse_event.as_str(),
                    "TEXT_MESSAGE_START" | "TEXT_MESSAGE_CONTENT"
                )
            })
            .collect())
    }

    pub fn protocol_events(
        &self,
        stream_key: &str,
    ) -> Result<Vec<AgentAguiProtocolEvent>, AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        if self.transient_protocol {
            let frames = {
                let buffer = self
                    .protocol_buffer
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                buffer
                    .sessions
                    .get(&stream_key)
                    .map(|session| session.frames.iter().cloned().collect::<Vec<_>>())
                    .unwrap_or_default()
            };
            return Ok(frames
                .into_iter()
                .map(|frame| frame.to_protocol_event())
                .collect());
        }
        let memory_events = self
            .sink
            .replay(&stream_key)
            .into_iter()
            .flat_map(|event| translate_protocol_events(&stream_key, &event))
            .collect::<Vec<_>>();
        let stored_events = match &self.replay_store {
            Some(store) => {
                // Delivery diagnostics describe history, not read availability.
                // A past dropped frame must not block later runs in this session.
                store
                    .replay_protocol_events(&stream_key)
                    .map_err(AgentAguiStreamError::ReplayReadFailed)?
            }
            None => Vec::new(),
        };
        let mut events = merge_protocol_events(stored_events, memory_events);
        // Older replay rows retain their original bytes; the public read boundary
        // applies the same visibility projection as new native output writes.
        for event in &mut events {
            project_product_visibility(&mut event.data);
        }
        Ok(events)
    }

    /// Incremental read of shared pre-encoded frames for SSE streaming.
    pub(crate) fn protocol_frames_since(
        &self,
        stream_key: &str,
        cursor: Option<u64>,
    ) -> Result<ProtocolFrameReadBatch, AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        let after = cursor.unwrap_or(0);
        let buffer = self
            .protocol_buffer
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(session) = buffer.sessions.get(&stream_key) else {
            return Ok(ProtocolFrameReadBatch {
                frames: Vec::new(),
                next_cursor: cursor,
                evicted_gap: false,
                oversized_drops: Vec::new(),
            });
        };
        let evicted_gap = match cursor {
            Some(c) => c < session.evicted_through_seq,
            None => session.evicted_through_seq > 0,
        };
        let start = session
            .frames
            .partition_point(|frame| frame.sequence <= after);
        let frames = session.frames.range(start..).cloned().collect::<Vec<_>>();
        let oversized_drops = session
            .oversized_drops
            .iter()
            .filter(|drop| drop.sequence > after)
            .cloned()
            .collect::<Vec<_>>();
        let mut latest = cursor;
        if let Some(last) = frames.last() {
            latest = Some(latest.map_or(last.sequence, |v| v.max(last.sequence)));
        }
        if let Some(last_drop) = oversized_drops.last() {
            latest = Some(latest.map_or(last_drop.sequence, |v| v.max(last_drop.sequence)));
        }
        if evicted_gap {
            latest = Some(latest.unwrap_or(0).max(session.evicted_through_seq));
        }
        Ok(ProtocolFrameReadBatch {
            frames,
            next_cursor: latest,
            evicted_gap,
            oversized_drops,
        })
    }

    /// Incremental read for consumers needing materialized `AgentAguiProtocolEvent`s:
    /// only frames recorded after `cursor` are returned, plus the new cursor.
    /// `None` means "read the retained history from the start". Durable-mode
    /// services return a full snapshot and no cursor.
    pub fn protocol_events_since(
        &self,
        stream_key: &str,
        cursor: Option<u64>,
    ) -> Result<(Vec<AgentAguiProtocolEvent>, Option<u64>), AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        if !self.transient_protocol {
            let events = self.protocol_events(&stream_key)?;
            return Ok((events, None));
        }
        let batch = self.protocol_frames_since(&stream_key, cursor)?;
        let events = batch
            .frames
            .into_iter()
            .map(|frame| frame.to_protocol_event())
            .collect();
        Ok((events, batch.next_cursor))
    }

    pub fn record_protocol_event(
        &self,
        stream_key: &str,
        event: AgentAguiProtocolEvent,
    ) -> Result<(), AgentAguiStreamError> {
        let stream_key = normalized_stream_key(stream_key)?;
        if self.transient_protocol {
            let (oversized, notify) = {
                let mut buffer = self
                    .protocol_buffer
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                buffer.push_event(stream_key.clone(), event)
            };
            if oversized {
                self.mark_incomplete(&stream_key, "protocol frame exceeds replay buffer capacity");
            }
            if let Some(notify) = notify {
                notify.notify_waiters();
            }
            return Ok(());
        }
        if let Some(store) = self.replay_store.as_ref()
            && let Err(error) = store.append_protocol_event(&stream_key, event) {
                store.record_delivery_failure(&stream_key, &error);
                return Err(AgentAguiStreamError::ReplayWriteFailed(error));
            }
        let notify = {
            let buffer = self
                .protocol_buffer
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            buffer
                .sessions
                .get(&stream_key)
                .map(|session| session.notify.clone())
        };
        if let Some(notify) = notify {
            notify.notify_waiters();
        }
        Ok(())
    }

    pub fn mark_incomplete(&self, stream_key: &str, detail: &str) {
        if let Some(store) = &self.replay_store {
            store.record_delivery_failure(stream_key, detail);
        }
    }

    pub fn ensure_complete(&self, stream_key: &str) -> Result<(), AgentAguiStreamError> {
        match self
            .replay_store
            .as_ref()
            .and_then(|store| store.replay_failure(stream_key))
        {
            Some(error) => Err(AgentAguiStreamError::ReplayIncomplete(error)),
            None => Ok(()),
        }
    }

    fn state(&self, stream_key: String) -> AgentAguiStreamState {
        let snapshot = self.sink.snapshot();
        AgentAguiStreamState {
            stream_key,
            active_streams: snapshot.active_streams,
            total_streams: snapshot.total_streams,
            total_replay_bytes: snapshot.total_replay_bytes,
            replay_evicted: snapshot.replay_evicted,
        }
    }
}

fn normalized_stream_key(stream_key: &str) -> Result<String, AgentAguiStreamError> {
    let stream_key = stream_key.trim();
    if stream_key.is_empty() {
        return Err(AgentAguiStreamError::StreamKeyRequired);
    }
    Ok(stream_key.to_string())
}

fn merge_agui_events(
    stored_events: Vec<AgentAguiEvent>,
    memory_events: Vec<AgentAguiEvent>,
) -> Vec<AgentAguiEvent> {
    let mut seen = BTreeSet::new();
    let mut merged = Vec::new();
    for event in stored_events.into_iter().chain(memory_events) {
        if seen.insert(event.id.clone()) {
            merged.push(event);
        }
    }
    merged
}

fn merge_protocol_events(
    stored_events: Vec<AgentAguiProtocolEvent>,
    memory_events: Vec<AgentAguiProtocolEvent>,
) -> Vec<AgentAguiProtocolEvent> {
    let mut seen = BTreeSet::new();
    let mut merged = Vec::new();
    for event in stored_events.into_iter().chain(memory_events) {
        // Repeated content is valid. Only a durable event identity is a dedup key.
        if let Some(key) = protocol_event_identity(&event)
            && !seen.insert(key) {
                continue;
            }
        merged.push(event);
    }
    merged
}

pub fn protocol_event_identity(event: &AgentAguiProtocolEvent) -> Option<String> {
    event
        .data
        .pointer("/metadata/tron/eventId")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

fn native_protocol_execution_terminal(sse_event: &str, data: &Value) -> bool {
    match sse_event {
        "RUN_FINISHED" => matches!(
            data.pointer("/outcome/type").and_then(Value::as_str),
            Some("success" | "interrupt")
        ),
        "RUN_ERROR" => !data
            .get("code")
            .and_then(Value::as_str)
            .is_some_and(|code| {
                code.starts_with("AGUI_") || code == "CHAT_STREAM_COMPLETION_UNAVAILABLE"
            }),
        _ => false,
    }
}

pub(crate) fn extract_frame_meta(sse_event: &str, data: &Value) -> ProtocolFrameMeta {
    ProtocolFrameMeta {
        event_id: data
            .pointer("/metadata/tron/eventId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        run_id: data.get("runId").and_then(Value::as_str).map(str::to_owned),
        parent_product_run_code: data
            .pointer("/metadata/tron/parentProductRunCode")
            .and_then(Value::as_str)
            .map(str::to_owned),
        framework_run_id: data
            .pointer("/metadata/framework/runId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        subagent_run_id: data
            .get("subagentRunId")
            .and_then(Value::as_str)
            .map(str::to_owned),
        is_native_terminal: native_protocol_execution_terminal(sse_event, data),
    }
}

// The lossless native/history codec deliberately retains private product reasoning.
// Its public transport projection follows the existing product visibility policy,
// at explicit SDK Content paths only; arbitrary user JSON is never traversed.
pub(crate) fn project_product_visibility(data: &mut Value) {
    let path = match data.get("type").and_then(Value::as_str) {
        Some("CUSTOM") if data.get("name").and_then(Value::as_str) == Some("framework.message") => {
            "/value/content"
        }
        Some("RUN_FINISHED") => "/result/content",
        _ => return,
    };
    if let Some(content) = data.pointer_mut(path).and_then(Value::as_array_mut) {
        content.retain_mut(|block| {
            if block.get("type").and_then(Value::as_str) != Some("json") {
                return true;
            }
            match block
                .pointer("/value/tronMessagePart/type")
                .and_then(Value::as_str)
            {
                Some(
                    "context" | "reasoning" | "compactionCheckpoint" | "toolCall" | "toolResult",
                ) => false,
                Some("reasoningSummary") => {
                    let Some(text) = block
                        .pointer("/value/tronMessagePart/text")
                        .and_then(Value::as_str)
                    else {
                        return false;
                    };
                    *block = serde_json::json!({"type":"text", "text":text});
                    true
                }
                _ => true,
            }
        });
    }
}
