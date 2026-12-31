use super::framework_storage::{SharedDatabase, business_transaction};
use crate::application::assistant::{
    AssistantRepository, NotificationPageQuery, NotificationPageStatus,
};
use crate::domain::assistant::*;
use eliteforge_agent_core as fw;
use rusqlite::{OptionalExtension, params};
use std::sync::{Arc, OnceLock};

#[derive(Clone)]
pub struct SqliteAssistantRepository {
    database: SharedDatabase,
    /// Framework session store; decides whether a session still has a native
    /// footprint. Bound once by the composition root.
    sessions: Arc<OnceLock<Arc<dyn eliteforge_agent_core::SessionLifecycleStore>>>,
}
impl SqliteAssistantRepository {
    pub fn connect(path: &str) -> Result<Self, AssistantError> {
        Ok(Self {
            database: SharedDatabase::open(path).map_err(storage)?,
            sessions: Arc::default(),
        })
    }
    /// Resolve the Framework session store of `host` for the native footprint checks.
    pub fn with_framework_host(
        self,
        host: &crate::application::agent::FrameworkHost,
    ) -> Result<Self, AssistantError> {
        let sessions = super::framework_storage::blocking(async {
            host.storage_framework()
                .await
                .map_err(|_| AssistantError::Storage)?
                .sessions()
                .map(|sessions| sessions.store)
                .map_err(|_| AssistantError::Storage)
        })?;
        self.sessions
            .set(sessions)
            .map_err(|_| AssistantError::Storage)?;
        Ok(self)
    }
    /// The subset of `codes` that still has a Framework session record.
    async fn framework_sessions(
        &self,
        codes: &[String],
    ) -> Result<std::collections::BTreeSet<String>, AssistantError> {
        if codes.is_empty() {
            return Ok(Default::default());
        }
        let sessions = self
            .sessions
            .get()
            .ok_or(AssistantError::Storage)?
            .clone();
        let records = sessions
            .get_sessions(codes)
            .await
            .map_err(|_| AssistantError::Storage)?;
        Ok(records.into_iter().flatten().map(|record| record.id).collect())
    }
    fn call<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut rusqlite::Connection) -> Result<T, AssistantError> + Send + 'static,
    ) -> Result<T, AssistantError> {
        self.database.call(f, || AssistantError::Storage)
    }
    fn retry_event(
        &self,
        event: &AssistantEvent,
        now: i64,
        delay_ms: i64,
        error: &str,
        busy: bool,
    ) -> Result<(), AssistantError> {
        let event = event.clone();
        let error = error.to_owned();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            let json: Option<String> = tx.query_row(
                "SELECT record_json FROM assistant_events WHERE event_id=?1 AND lease_token=?2 AND status='Running' AND lease_until>=?3",
                params![event.event_id, event.lease_token, now], |r| r.get(0),
            ).optional().map_err(storage)?;
            let mut record: AssistantEvent = decode(json.ok_or(AssistantError::Conflict)?)?;
            record.status = AssistantEventStatus::Queued;
            record.available_at = now + delay_ms;
            record.lease_until = None;
            record.lease_token = None;
            record.result = Some(error);
            if busy {
                record.attempts = record.attempts.saturating_sub(1);
            }
            tx.execute(
                "UPDATE assistant_events SET status='Queued',available_at=?2,lease_until=NULL,lease_token=NULL,attempts=?3,record_json=?4 WHERE event_id=?1",
                params![record.event_id, record.available_at, record.attempts, encode(&record)?],
            ).map_err(storage)?;
            tx.commit().map_err(storage)
        })
    }
}
// Validate against the same transaction that stores the assessment or delivery.
fn validate_work_snapshot(
    connection: &rusqlite::Connection,
    change: &AssistantWorkChange,
) -> Result<(), AssistantError> {
    let state: Option<(String, u8, Option<String>)> = connection.query_row(
        "SELECT status,progress_value,execution_result FROM tasks WHERE task_code=?1 AND owner_assistant_code=?2 AND archived_at IS NULL",
        params![change.task_code, change.assistant_code],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).optional().map_err(storage)?;
    let (status, progress, result) = state.ok_or(AssistantError::NotFound)?;
    if change.kind.actionable() {
        if status == crate::domain::task::CLOSED_STATUS_CODE {
            return Err(AssistantError::Conflict);
        }
    } else if change.kind == WorkChangeKind::Progress {
        if status == crate::domain::task::CLOSED_STATUS_CODE
            || result.as_deref().map(str::trim)
                != change.task_snapshot["executionResult"]
                    .as_str()
                    .map(str::trim)
        {
            return Err(AssistantError::Conflict);
        }
    } else if serde_json::json!({"status":status,"progress":progress,"executionResult":result})
        != change.task_snapshot
    {
        return Err(AssistantError::Conflict);
    }
    if change.kind == WorkChangeKind::Completed {
        let unfinished: bool = connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE parent_task_code=?1 AND status!=?2 AND archived_at IS NULL)",
            params![change.task_code, crate::domain::task::CLOSED_STATUS_CODE], |row| row.get(0),
        ).map_err(storage)?;
        if unfinished {
            return Err(AssistantError::Conflict);
        }
    }
    Ok(())
}
fn storage(e: rusqlite::Error) -> AssistantError {
    tracing::error!("PersonAI SQLite: {e}");
    AssistantError::Storage
}
fn storage_error(error: &fw::StateError) -> AssistantError {
    tracing::error!("PersonAI Framework storage: {error}");
    AssistantError::Storage
}
fn encode<T: serde::Serialize>(v: &T) -> Result<String, AssistantError> {
    serde_json::to_string(v).map_err(|_| AssistantError::Storage)
}
fn decode<T: serde::de::DeserializeOwned>(s: String) -> Result<T, AssistantError> {
    serde_json::from_str(&s).map_err(|_| AssistantError::Storage)
}
/// Session and candidate codes referenced by a notification target payload.
fn target_codes(n: &PlatformNotification) -> (Option<String>, Option<String>) {
    let code = |key: &str| {
        n.target
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    (code("sessionCode"), code("candidateCode"))
}

fn load_events(
    c: &rusqlite::Connection,
    sql: &str,
    code: &str,
) -> Result<Vec<AssistantEvent>, AssistantError> {
    let mut q = c.prepare(sql).map_err(storage)?;
    q.query_map([code], |r| r.get::<_, String>(0))
        .map_err(storage)?
        .map(|r| decode(r.map_err(storage)?))
        .collect()
}

fn prune_completed_heartbeat_events(
    connection: &rusqlite::Connection,
    assistant_code: Option<&str>,
) -> Result<usize, AssistantError> {
    connection
        .execute(
            "DELETE FROM assistant_events
             WHERE source='Heartbeat' AND status IN ('Completed','Failed','Skipped')
               AND (?1 IS NULL OR assistant_code=?1)
               AND EXISTS (
                   SELECT 1 FROM assistant_events newer
                   WHERE newer.assistant_code=assistant_events.assistant_code
                     AND newer.source='Heartbeat' AND (
                         newer.available_at>assistant_events.available_at
                         OR (newer.available_at=assistant_events.available_at AND newer.event_id>assistant_events.event_id))
                   LIMIT 1 OFFSET ?2
               )",
            params![assistant_code, (HEARTBEAT_HISTORY_LIMIT - 1) as i64],
        )
        .map_err(storage)
}

/// Heartbeat sessions of every assistant, newest first, keyed by assistant.
/// Recency is the record's creation time with the session code as the tie
/// breaker: the table has no insertion-order column, so the ranking is done
/// in Rust. Records that cannot be read are never ranked and never pruned.
fn heartbeat_sessions_by_recency(
    connection: &rusqlite::Connection,
) -> Result<std::collections::BTreeMap<String, Vec<(i64, String)>>, AssistantError> {
    let mut ranked: std::collections::BTreeMap<String, Vec<(i64, String)>> = Default::default();
    let mut query = connection
        .prepare("SELECT assistant_code,session_code,record_json FROM assistant_sessions WHERE purpose='Heartbeat'")
        .map_err(storage)?;
    for row in query
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(storage)?
    {
        let (assistant_code, session_code, json) = row.map_err(storage)?;
        let Ok(session) = serde_json::from_str::<AssistantSession>(&json) else {
            tracing::warn!(
                session_code,
                "PersonAI heartbeat session record is unreadable; it is never pruned"
            );
            continue;
        };
        ranked
            .entry(assistant_code)
            .or_default()
            .push((session.created_at, session_code));
    }
    for sessions in ranked.values_mut() {
        sessions.sort_by(|a, b| b.cmp(a));
    }
    Ok(ranked)
}

/// Whether `code` is a heartbeat session past the retention window: at least
/// `HEARTBEAT_HISTORY_LIMIT` heartbeat sessions of its assistant are newer.
pub(crate) fn heartbeat_session_expired(
    connection: &rusqlite::Connection,
    code: &str,
) -> Result<bool, AssistantError> {
    Ok(heartbeat_sessions_by_recency(connection)?
        .into_values()
        .find_map(|sessions| {
            sessions
                .iter()
                .position(|(_, session_code)| session_code == code)
                .map(|position| position >= HEARTBEAT_HISTORY_LIMIT)
        })
        .unwrap_or(false))
}

/// Newest first by creation time, then session code; the table has no
/// insertion-order column, so recency is decided from the records.
fn newest_first(a: &AssistantSession, b: &AssistantSession) -> std::cmp::Ordering {
    b.created_at
        .cmp(&a.created_at)
        .then_with(|| b.session_code.cmp(&a.session_code))
}

/// Heartbeat sessions beyond the retention window, oldest first.
fn expired_heartbeat_sessions(
    connection: &rusqlite::Connection,
) -> Result<Vec<String>, AssistantError> {
    let mut expired: Vec<(i64, String)> = heartbeat_sessions_by_recency(connection)?
        .into_values()
        .flat_map(|sessions| {
            sessions
                .into_iter()
                .skip(HEARTBEAT_HISTORY_LIMIT)
                .collect::<Vec<_>>()
        })
        .collect();
    expired.sort();
    Ok(expired.into_iter().map(|(_, code)| code).collect())
}

/// The expired heartbeat sessions that hold no pending product work, with
/// whether a workspace is linked to each. Codes are bound in Rust.
fn prunable_heartbeat_sessions(
    connection: &rusqlite::Connection,
    codes: &[String],
) -> Result<std::collections::BTreeMap<String, bool>, AssistantError> {
    let selected = super::in_lists::InList::new(1, codes.iter().map(String::as_str));
    let mut query = connection
        .prepare(&format!(
            "SELECT s.session_code, EXISTS(SELECT 1 FROM workspace_session_links l WHERE l.session_id=s.session_code)
             FROM assistant_sessions s
             WHERE s.purpose='Heartbeat' AND s.session_code IN ({})
               AND NOT EXISTS (SELECT 1 FROM assistant_events e WHERE (e.session_code=s.session_code OR e.event_id=s.correlation_key)
                               AND (e.source!='Heartbeat' OR e.status IN ('Queued','Running','AwaitingInput')))
               AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.work_session_code=s.session_code)
               AND NOT EXISTS (SELECT 1 FROM collaboration_threads t WHERE t.session_id=s.session_code)
               AND NOT EXISTS (SELECT 1 FROM assistant_work_changes w WHERE w.session_code=s.session_code AND w.resolved_at IS NULL)",
            selected.placeholders()
        ))
        .map_err(storage)?;
    query
        .query_map(selected.params(), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
        })
        .map_err(storage)?
        .collect::<Result<std::collections::BTreeMap<_, _>, _>>()
        .map_err(storage)
}

/// Most expired heartbeat sessions one sweep returns (the former `LIMIT 50`),
/// oldest first.
const HEARTBEAT_PRUNE_BATCH: usize = 50;
/// Most session codes bound by one statement; longer lists are split.
const SESSION_CODE_CHUNK: usize = 500;

impl AssistantRepository for SqliteAssistantRepository {
    fn soul(&mut self, code: &str) -> Result<AssistantSoul, AssistantError> {
        let code = code.to_owned();
        self.call(move |c| {
            let json: Option<String> = c.query_row("SELECT s.record_json FROM assistant_souls s JOIN assistants d USING(assistant_code) WHERE s.assistant_code=?1", [code], |r| r.get(0)).optional().map_err(storage)?;
            let mut soul: AssistantSoul = decode(json.ok_or(AssistantError::NotFound)?)?;
            if soul.state != crate::domain::assistant::SoulState::Ready {
                if !soul.name_confirmed && soul.name == "未命名" { soul.name = "PersonAI".into(); }
                if soul.markdown.trim().is_empty() {
                    soul.markdown = AssistantSoul::new(&soul.assistant_code, &soul.name).markdown;
                }
                soul.state = crate::domain::assistant::SoulState::Ready;
                soul.name_confirmed = true;
                soul.pending_interaction_id = None;
                c.execute("UPDATE assistant_souls SET name=?2,state=?3,record_json=?4 WHERE assistant_code=?1", params![soul.assistant_code, soul.name, format!("{:?}", soul.state), encode(&soul)?]).map_err(storage)?;
            }
            Ok(soul)
        })
    }
    fn save_soul(&mut self, soul: &AssistantSoul) -> Result<(), AssistantError> {
        let soul = soul.clone();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            tx.execute(
                "UPDATE assistant_souls SET name=?2,state=?3,record_json=?4 WHERE assistant_code=?1",
                params![soul.assistant_code, soul.name, format!("{:?}", soul.state), encode(&soul)?],
            )
            .map_err(storage)?;
            tx.commit().map_err(storage)
        })
    }

    fn create(
        &mut self,
        d: &Assistant,
        definition: &crate::domain::agent::PlatformInternalAgentConfig,
    ) -> Result<(), AssistantError> {
        let (d, definition) = (d.clone(), definition.clone());
        self.call(move|c|{
            let tx=business_transaction(c,rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            let soul = AssistantSoul::new(&d.assistant_code,&definition.name);
            tx.execute("INSERT INTO assistant_souls(assistant_code,name,state,record_json) VALUES(?1,?2,?3,?4)",params![d.assistant_code,soul.name,format!("{:?}", soul.state),encode(&soul)?]).map_err(storage)?;
            tx.execute("INSERT INTO platform_internal_agent_configs(agent_code,config_json) VALUES(?1,?2)",params![definition.agent_code,encode(&definition)?]).map_err(storage)?;
            tx.execute("INSERT INTO agent_workspace_grant_policies(agent_code) VALUES(?1)",[&d.assistant_code]).map_err(storage)?;
            tx.execute("INSERT INTO assistants(assistant_code,record_json,kind,enabled,heartbeat_minutes,next_heartbeat_at,is_main) VALUES(?1,?2,?3,?4,?5,?6,0)",params![d.assistant_code,encode(&d)?,format!("{:?}", d.kind),d.enabled,d.heartbeat_minutes,d.created_at+i64::from(d.heartbeat_minutes)*60000]).map_err(storage)?;
            tx.commit().map_err(storage)
        })
    }

    fn list(&mut self) -> Result<Vec<Assistant>, AssistantError> {
        self.call(|c| {
            let mut q = c
                .prepare("SELECT record_json,is_main FROM assistants ORDER BY assistant_code")
                .map_err(storage)?;
            q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?)))
                .map_err(storage)?
                .map(|r| {
                    let (json, main) = r.map_err(storage)?;
                    let mut d: Assistant = decode(json)?;
                    d.is_main = main;
                    Ok(d)
                })
                .collect()
        })
    }
    fn save(&mut self, d: &Assistant) -> Result<(), AssistantError> {
        let d = d.clone();
        self.call(move|c|{c.execute("INSERT INTO assistants(assistant_code,record_json,kind,enabled,heartbeat_minutes,next_heartbeat_at,is_main) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(assistant_code) DO UPDATE SET record_json=excluded.record_json,kind=excluded.kind,enabled=excluded.enabled,heartbeat_minutes=excluded.heartbeat_minutes,next_heartbeat_at=CASE WHEN assistants.heartbeat_minutes!=excluded.heartbeat_minutes OR (assistants.enabled=0 AND excluded.enabled=1) THEN excluded.next_heartbeat_at ELSE assistants.next_heartbeat_at END",params![d.assistant_code,encode(&d)?,format!("{:?}", d.kind),d.enabled,d.heartbeat_minutes,d.updated_at+i64::from(d.heartbeat_minutes)*60000,d.is_main]).map_err(storage)?;Ok(())})
    }
    fn delete(&mut self, code: &str) -> Result<(), AssistantError> {
        let code = code.to_owned();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let is_main: Option<bool> = tx
                .query_row("SELECT is_main FROM assistants WHERE assistant_code=?1", [&code], |r| r.get(0))
                .optional()
                .map_err(storage)?;
            if is_main.ok_or(AssistantError::NotFound)? {
                return Err(AssistantError::Conflict);
            }
            let busy: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM assistant_events WHERE assistant_code=?1 AND status IN ('Queued','Running','AwaitingInput'))",
                [&code], |r| r.get(0),
            ).map_err(storage)?;
            if busy {
                return Err(AssistantError::Conflict);
            }
            super::agent_management_repository::delete_platform_internal_agent_records(&tx, &code)
                .map_err(storage)?;
            tx.execute("DELETE FROM assistant_heartbeat_check_states WHERE assistant_code=?1", [&code]).map_err(storage)?;
            tx.execute("DELETE FROM assistant_session_recovery_states WHERE assistant_code=?1", [&code]).map_err(storage)?;
            tx.execute("DELETE FROM assistant_events WHERE assistant_code=?1", [&code]).map_err(storage)?;
            tx.execute("DELETE FROM assistant_sessions WHERE assistant_code=?1", [&code]).map_err(storage)?;
            tx.execute("DELETE FROM assistant_souls WHERE assistant_code=?1", [&code]).map_err(storage)?;
            tx.execute("DELETE FROM assistants WHERE assistant_code=?1", [&code]).map_err(storage)?;
            tx.commit().map_err(storage)
        })
    }
    fn designate_main(&mut self, code: &str) -> Result<(), AssistantError> {
        let code = code.to_owned();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let current: Option<String> = tx
                .query_row(
                    "SELECT assistant_code FROM assistants WHERE is_main=1",
                    [],
                    |row| row.get(0),
                )
                .optional()
                .map_err(storage)?;
            if let Some(current) = current {
                return if current == code {
                    Ok(())
                } else {
                    Err(AssistantError::Conflict)
                };
            }
            if tx
                .execute(
                    "UPDATE assistants SET is_main=1 WHERE assistant_code=?1",
                    [code],
                )
                .map_err(storage)?
                != 1
            {
                return Err(AssistantError::NotFound);
            }
            tx.commit().map_err(storage)
        })
    }
    fn resolve_session(
        &mut self,
        s: &AssistantSession,
    ) -> Result<AssistantSession, AssistantError> {
        let s = s.clone();
        self.call(move|c|{let tx=business_transaction(c,rusqlite::TransactionBehavior::Immediate).map_err(storage)?;tx.execute("INSERT INTO assistant_sessions(session_code,assistant_code,purpose,correlation_key,record_json) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(assistant_code,purpose,correlation_key) DO NOTHING",params![s.session_code,s.assistant_code,format!("{:?}",s.purpose),s.correlation_key,encode(&s)?]).map_err(storage)?;let json=tx.query_row("SELECT record_json FROM assistant_sessions WHERE assistant_code=?1 AND purpose=?2 AND correlation_key=?3",params![s.assistant_code,format!("{:?}",s.purpose),s.correlation_key],|r|r.get(0)).map_err(storage)?;tx.commit().map_err(storage)?;decode(json)})
    }
    fn sessions(&mut self, code: &str) -> Result<Vec<AssistantSession>, AssistantError> {
        let code = code.to_owned();
        self.call(move |c| {
            let mut q = c
                .prepare("SELECT record_json FROM assistant_sessions WHERE assistant_code=?1")
                .map_err(storage)?;
            let mut sessions: Vec<AssistantSession> = q
                .query_map([code], |r| r.get::<_, String>(0))
                .map_err(storage)?
                .map(|r| decode(r.map_err(storage)?))
                .collect::<Result<Vec<AssistantSession>, _>>()?;
            sessions.sort_by(newest_first);
            Ok(sessions)
        })
    }
    /// Heartbeat sessions past the retention window with no pending product work
    /// whose chat is either linked to a workspace or has no native footprint.
    fn expired_heartbeat_sessions(&mut self) -> Result<Vec<String>, AssistantError> {
        let expired = self.call(|c| expired_heartbeat_sessions(c))?;
        // Pending product work keeps a session; the guards run in SQL over
        // bounded code lists, oldest first, until one batch is collected.
        let mut candidates: Vec<(String, bool)> = Vec::new();
        for chunk in expired.chunks(SESSION_CODE_CHUNK) {
            if candidates.len() >= HEARTBEAT_PRUNE_BATCH {
                break;
            }
            let codes = chunk.to_vec();
            let prunable = self.call(move |c| prunable_heartbeat_sessions(c, &codes))?;
            candidates.extend(chunk.iter().filter_map(|code| {
                prunable
                    .get(code)
                    .copied()
                    .map(|linked| (code.clone(), linked))
            }));
        }
        candidates.truncate(HEARTBEAT_PRUNE_BATCH);
        let unlinked: Vec<String> = candidates
            .iter()
            .filter(|(_, linked)| !linked)
            .map(|(code, _)| code.clone())
            .collect();
        let owned = super::framework_storage::blocking(self.framework_sessions(&unlinked))?;
        Ok(candidates
            .into_iter()
            .filter(|(code, linked)| *linked || !owned.contains(code))
            .map(|(code, _)| code)
            .collect())
    }
    /// Delete a pruned heartbeat session only when the Framework owns no
    /// session record for it; the check and the delete share one transaction.
    fn delete_empty_heartbeat_session(&mut self, code: &str) -> Result<(), AssistantError> {
        let code = code.to_owned();
        let mut failure: Option<AssistantError> = None;
        super::framework_storage::blocking(async {
            self.database
                .runtime()
                .transaction(async {
                    let check_code = code.clone();
                    let eligible: bool = match self.call(move |c| {
                        if !heartbeat_session_expired(c, &check_code)? {
                            return Ok(false);
                        }
                        c.query_row(
                            "SELECT EXISTS(SELECT 1 FROM assistant_sessions s WHERE s.session_code=?1 AND s.purpose='Heartbeat'
                             AND NOT EXISTS(SELECT 1 FROM workspace_session_links l WHERE l.session_id=s.session_code)
                             AND NOT EXISTS(SELECT 1 FROM assistant_events e WHERE (e.session_code=s.session_code OR e.event_id=s.correlation_key) AND (e.source!='Heartbeat' OR e.status IN ('Queued','Running','AwaitingInput')))
                             AND NOT EXISTS(SELECT 1 FROM tasks t WHERE t.work_session_code=s.session_code)
                             AND NOT EXISTS(SELECT 1 FROM collaboration_threads t WHERE t.session_id=s.session_code)
                             AND NOT EXISTS(SELECT 1 FROM assistant_work_changes w WHERE w.session_code=s.session_code AND w.resolved_at IS NULL))",
                            [check_code], |r| r.get(0),
                        ).map_err(storage)
                    }) {
                        Ok(eligible) => eligible,
                        Err(error) => {
                            failure = Some(error);
                            return Err(fw::StateError::Backend("heartbeat session check failed".into()));
                        }
                    };
                    if eligible {
                        let owned = match self.framework_sessions(std::slice::from_ref(&code)).await {
                            Ok(owned) => owned,
                            Err(error) => {
                                failure = Some(error);
                                return Err(fw::StateError::Backend("heartbeat session check failed".into()));
                            }
                        };
                        if !owned.contains(&code) {
                            let deleted = self.call(move |c| {
                                let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
                                tx.execute("DELETE FROM assistant_events WHERE source='Heartbeat' AND EXISTS(SELECT 1 FROM assistant_sessions s WHERE s.session_code=?1 AND (assistant_events.session_code=s.session_code OR assistant_events.event_id=s.correlation_key))", [&code]).map_err(storage)?;
                                tx.execute("DELETE FROM assistant_sessions WHERE session_code=?1 AND purpose='Heartbeat'", [&code]).map_err(storage)?;
                                tx.commit().map_err(storage)
                            });
                            if let Err(error) = deleted {
                                failure = Some(error);
                                return Err(fw::StateError::Backend("heartbeat session delete failed".into()));
                            }
                        }
                    }
                    Ok(())
                })
                .await
                .map_err(|error| failure.unwrap_or_else(|| storage_error(&error)))
        })
    }
    fn session(&mut self, code: &str) -> Result<Option<AssistantSession>, AssistantError> {
        let code = code.to_owned();
        self.call(move |c| {
            c.query_row(
                "SELECT record_json FROM assistant_sessions WHERE session_code=?1",
                [code],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(storage)?
            .map(decode)
            .transpose()
        })
    }
    fn enqueue(&mut self, e: &AssistantEvent) -> Result<AssistantEvent, AssistantError> {
        let e = e.clone();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            tx.execute("INSERT INTO assistant_events(event_id,assistant_code,dedup_key,source,session_code,status,available_at,record_json) VALUES(?1,?2,?3,?4,?5,'Queued',?6,?7) ON CONFLICT(dedup_key) DO NOTHING",params![e.event_id,e.assistant_code,e.dedup_key,format!("{:?}",e.source),e.session_code,e.available_at,encode(&e)?]).map_err(storage)?;
            let record = tx.query_row("SELECT record_json FROM assistant_events WHERE dedup_key=?1", [&e.dedup_key], |r| r.get::<_, String>(0)).map_err(storage)?;
            let result = decode(record)?;
            if e.source == AssistantEventSource::Heartbeat {
                prune_completed_heartbeat_events(&tx, Some(&e.assistant_code))?;
            }
            tx.commit().map_err(storage)?;
            Ok(result)
        })
    }
    fn events(&mut self, code: &str) -> Result<Vec<AssistantEvent>, AssistantError> {
        let code = code.to_owned();
        self.call(move|c|load_events(c,"SELECT record_json FROM assistant_events WHERE assistant_code=?1 ORDER BY available_at DESC,event_id DESC LIMIT 200",&code))
    }
    fn activity_events(&mut self, code: &str) -> Result<Vec<AssistantEvent>, AssistantError> {
        let code = code.to_owned();
        self.call(move |c| {
            // Every non-heartbeat event plus the heartbeat events within the
            // newest `HEARTBEAT_HISTORY_LIMIT` of the assistant; recency is
            // the availability time with the event id as the tie breaker.
            let mut query = c
                .prepare(
                    "SELECT event.record_json FROM assistant_events event
                     WHERE event.assistant_code=?1 AND (event.source!='Heartbeat' OR (
                         SELECT COUNT(*) FROM assistant_events heartbeat
                         WHERE heartbeat.assistant_code=?1 AND heartbeat.source='Heartbeat'
                           AND (heartbeat.available_at>event.available_at
                                OR (heartbeat.available_at=event.available_at AND heartbeat.event_id>event.event_id))
                     ) < ?2)
                     ORDER BY event.available_at DESC,event.event_id DESC LIMIT 200",
                )
                .map_err(storage)?;
            query
                .query_map(params![code, HEARTBEAT_HISTORY_LIMIT as i64], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(storage)?
                .map(|row| decode(row.map_err(storage)?))
                .collect()
        })
    }
    fn prune_heartbeat_events(&mut self) -> Result<usize, AssistantError> {
        self.call(|c| prune_completed_heartbeat_events(c, None))
    }
    fn claim(&mut self, now: i64, lease_ms: i64) -> Result<Option<AssistantEvent>, AssistantError> {
        self.call(move|c|{let tx=business_transaction(c,rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
 let json:Option<String>=tx.query_row("SELECT e.record_json FROM assistant_events e JOIN assistants d USING(assistant_code) WHERE (d.enabled=1 OR e.source='UserMessage') AND e.available_at<=?1 AND (e.status='Queued' OR (e.status='Running' AND e.lease_until<?1)) AND NOT EXISTS(SELECT 1 FROM assistant_events busy WHERE busy.session_code=e.session_code AND e.session_code IS NOT NULL AND ((busy.status='Running' AND busy.lease_until>=?1) OR (busy.status='AwaitingInput' AND e.source!='UserMessage'))) AND NOT EXISTS(SELECT 1 FROM assistant_events busy WHERE e.source='Heartbeat' AND busy.source='Heartbeat' AND busy.assistant_code=e.assistant_code AND busy.event_id!=e.event_id AND busy.status='Running' AND busy.lease_until>=?1) AND NOT EXISTS(SELECT 1 FROM assistant_events busy WHERE d.kind='Memory' AND e.source!='UserMessage' AND busy.assistant_code=e.assistant_code AND busy.event_id!=e.event_id AND busy.status='Running' AND busy.lease_until>=?1 AND busy.source!='UserMessage') ORDER BY e.available_at,e.event_id LIMIT 1",[now],|r|r.get(0)).optional().map_err(storage)?;
 let Some(json)=json else {return Ok(None)};let mut e:AssistantEvent=decode(json)?;e.status=AssistantEventStatus::Running;e.lease_token=Some(eliteforge_agent_core::SessionRecord::new("").id);e.lease_until=Some(now+lease_ms.max(1000));e.attempts+=1;
 tx.execute("UPDATE assistant_events SET status='Running',lease_until=?2,lease_token=?3,attempts=?4,record_json=?5 WHERE event_id=?1",params![e.event_id,e.lease_until,e.lease_token,e.attempts,encode(&e)?]).map_err(storage)?;tx.commit().map_err(storage)?;Ok(Some(e))})
    }
    fn finish(
        &mut self,
        id: &str,
        token: &str,
        status: AssistantEventStatus,
        result: &str,
        now: i64,
    ) -> Result<(), AssistantError> {
        let (id, token, result) = (id.to_owned(), token.to_owned(), result.to_owned());
        self.call(move|c|{let tx=business_transaction(c,rusqlite::TransactionBehavior::Immediate).map_err(storage)?;let json:Option<String>=tx.query_row("SELECT record_json FROM assistant_events WHERE event_id=?1 AND lease_token=?2 AND status='Running' AND lease_until>=?3",params![id,token,now],|r|r.get(0)).optional().map_err(storage)?;let mut e:AssistantEvent=decode(json.ok_or(AssistantError::Conflict)?)?;e.status=status;e.result=Some(result);e.lease_until=None;e.lease_token=None;if tx.execute("UPDATE assistant_events SET status=?3,lease_until=NULL,lease_token=NULL,record_json=?4 WHERE event_id=?1 AND lease_token=?2",params![id,token,format!("{status:?}"),encode(&e)?]).map_err(storage)?!=1{return Err(AssistantError::Conflict)}
if e.source == AssistantEventSource::Heartbeat && matches!(status, AssistantEventStatus::Completed | AssistantEventStatus::Failed | AssistantEventStatus::Skipped) { prune_completed_heartbeat_events(&tx, Some(&e.assistant_code))?; }
tx.commit().map_err(storage)})
    }
    fn attach_session(
        &mut self,
        id: &str,
        token: &str,
        session: &str,
    ) -> Result<(), AssistantError> {
        let (id, token, session) = (id.to_owned(), token.to_owned(), session.to_owned());
        self.call(move|c|{let json:Option<String>=c.query_row("SELECT record_json FROM assistant_events WHERE event_id=?1 AND lease_token=?2 AND status='Running'",params![id,token],|r|r.get(0)).optional().map_err(storage)?;let mut e:AssistantEvent=decode(json.ok_or(AssistantError::Conflict)?)?;e.session_code=Some(session.clone());c.execute("UPDATE assistant_events SET session_code=?3,record_json=?4 WHERE event_id=?1 AND lease_token=?2",params![id,token,session,encode(&e)?]).map_err(storage)?;Ok(())})
    }
    fn renew(
        &mut self,
        event: &AssistantEvent,
        now: i64,
        lease_ms: i64,
    ) -> Result<(), AssistantError> {
        let event = event.clone();
        self.call(move |c| {
            let tx=business_transaction(c,rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            let json:Option<String>=tx.query_row("SELECT record_json FROM assistant_events WHERE event_id=?1 AND lease_token=?2 AND status='Running' AND lease_until>=?3",params![event.event_id,event.lease_token,now],|r|r.get(0)).optional().map_err(storage)?;
            let mut record:AssistantEvent=decode(json.ok_or(AssistantError::Conflict)?)?;
            record.lease_until=Some(now+lease_ms);
            tx.execute("UPDATE assistant_events SET lease_until=?2,record_json=?3 WHERE event_id=?1",params![record.event_id,record.lease_until,encode(&record)?]).map_err(storage)?;
            tx.commit().map_err(storage)
        })
    }
    fn retry(
        &mut self,
        event: &AssistantEvent,
        now: i64,
        delay_ms: i64,
        error: &str,
    ) -> Result<(), AssistantError> {
        self.retry_event(event, now, delay_ms, error, false)
    }
    fn defer_busy(
        &mut self,
        event: &AssistantEvent,
        now: i64,
        delay_ms: i64,
    ) -> Result<(), AssistantError> {
        self.retry_event(
            event,
            now,
            delay_ms,
            "Waiting for the current PersonAI run",
            true,
        )
    }
    fn resolve_awaiting_input(
        &mut self,
        session: &str,
        summary: &str,
        _now: i64,
    ) -> Result<(), AssistantError> {
        let session = session.to_owned();
        let summary = summary.to_owned();
        self.call(move|c|{
            let tx=business_transaction(c,rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            let rows={let mut q=tx.prepare("SELECT record_json FROM assistant_events WHERE session_code=?1 AND status='AwaitingInput'").map_err(storage)?;q.query_map([&session],|r|r.get::<_,String>(0)).map_err(storage)?.collect::<Result<Vec<_>,_>>().map_err(storage)?};
            for json in rows {
                let mut event:AssistantEvent=decode(json)?;event.status=AssistantEventStatus::Completed;event.result=Some(summary.clone());
                tx.execute("UPDATE assistant_events SET status='Completed',record_json=?2 WHERE event_id=?1",params![event.event_id,encode(&event)?]).map_err(storage)?;
                if event.source == AssistantEventSource::Heartbeat { prune_completed_heartbeat_events(&tx, Some(&event.assistant_code))?; }
            }
            tx.commit().map_err(storage)
        })
    }
    fn schedule_heartbeats(&mut self, now: i64) -> Result<(), AssistantError> {
        self.schedule_heartbeats_filtered(now, None)
    }
    fn schedule_heartbeats_for(
        &mut self,
        now: i64,
        allowed_codes: &[String],
    ) -> Result<(), AssistantError> {
        if allowed_codes.is_empty() {
            return Ok(());
        }
        self.schedule_heartbeats_filtered(now, Some(allowed_codes.to_vec()))
    }
    fn due_heartbeat_codes(&mut self, now: i64) -> Result<Vec<String>, AssistantError> {
        self.call(move |c| {
            let mut q = c
                .prepare("SELECT assistant_code FROM assistants WHERE enabled=1 AND next_heartbeat_at<=?1")
                .map_err(storage)?;
            q.query_map([now], |r| r.get::<_, String>(0))
                .map_err(storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage)
        })
    }
    fn notify(&mut self, n: &PlatformNotification) -> Result<PlatformNotification, AssistantError> {
        let n = n.clone();
        let (target_session_code, candidate_code) = target_codes(&n);
        self.call(move|c|{c.execute("INSERT INTO platform_notifications(notification_id,dedup_key,assistant_code,target_session_code,candidate_code,read_at,archived_at,record_json,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(dedup_key) DO NOTHING",params![n.id,n.dedup_key,n.assistant_code,target_session_code,candidate_code,n.read_at,n.archived_at,encode(&n)?,n.created_at]).map_err(storage)?;decode(c.query_row("SELECT record_json FROM platform_notifications WHERE dedup_key=?1",[n.dedup_key],|r|r.get(0)).map_err(storage)?)})
    }
    fn notify_replacing(
        &mut self,
        notification: &PlatformNotification,
        prior_kinds: &[String],
    ) -> Result<PlatformNotification, AssistantError> {
        let (notification, prior_kinds) = (notification.clone(), prior_kinds.to_vec());
        self.call(move |connection| {
            let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            if let Some(candidate) = notification.target["candidateCode"].as_str() {
                let prior = {
                    let mut query = tx.prepare("SELECT record_json FROM platform_notifications WHERE candidate_code=?1").map_err(storage)?;
                    query.query_map([candidate], |row| row.get::<_,String>(0)).map_err(storage)?
                        .collect::<Result<Vec<_>,_>>().map_err(storage)?
                };
                for json in prior {
                    let mut old: PlatformNotification = decode(json)?;
                    if old.category == "Skill" && old.assistant_code == notification.assistant_code
                        && old.dedup_key != notification.dedup_key && old.resolved_at.is_none()
                        && prior_kinds.contains(&old.title) {
                        old.resolved_at = Some(notification.created_at);
                        tx.execute("UPDATE platform_notifications SET record_json=?2 WHERE notification_id=?1",params![old.id,encode(&old)?]).map_err(storage)?;
                    }
                }
            }
            let (target_session_code,candidate_code)=target_codes(&notification);
            tx.execute("INSERT INTO platform_notifications(notification_id,dedup_key,assistant_code,target_session_code,candidate_code,read_at,archived_at,record_json,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9) ON CONFLICT(dedup_key) DO NOTHING",params![notification.id,notification.dedup_key,notification.assistant_code,target_session_code,candidate_code,notification.read_at,notification.archived_at,encode(&notification)?,notification.created_at]).map_err(storage)?;
            let result = decode(tx.query_row("SELECT record_json FROM platform_notifications WHERE dedup_key=?1",[&notification.dedup_key],|row|row.get(0)).map_err(storage)?)?;
            tx.commit().map_err(storage)?;
            Ok(result)
        })
    }

    fn record_work_change(
        &mut self,
        change: &AssistantWorkChange,
        fingerprint: &str,
    ) -> Result<AssistantWorkChange, AssistantError> {
        let change = change.clone();
        let fingerprint = fingerprint.to_owned();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            let previous: Option<(String, String)> = tx.query_row(
                "SELECT fingerprint,record_json FROM assistant_work_changes WHERE assistant_code=?1 AND task_code=?2 AND change_key=?3",
                params![change.assistant_code,change.task_code,change.change_key], |r| Ok((r.get(0)?,r.get(1)?))).optional().map_err(storage)?;
            if let Some((old_fingerprint, json)) = previous {
                if old_fingerprint != fingerprint { return Err(AssistantError::Conflict); }
                return decode(json);
            }
            let identical: Option<String> = tx.query_row("SELECT record_json FROM assistant_work_changes WHERE assistant_code=?1 AND task_code=?2 AND fingerprint=?3",
                params![change.assistant_code,change.task_code,fingerprint], |r| r.get(0)).optional().map_err(storage)?;
            if let Some(json) = identical { return decode(json); }
            validate_work_snapshot(&tx, &change)?;
            if change.kind == WorkChangeKind::Completed {
                let unresolved: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM assistant_work_changes WHERE assistant_code=?1 AND task_code=?2 AND kind IN ('NeedsDecision','Blocked') AND resolved_at IS NULL)", params![change.assistant_code,change.task_code], |r| r.get(0)).map_err(storage)?;
                if unresolved { return Err(AssistantError::Conflict); }
            }
            tx.execute("INSERT INTO assistant_work_changes(change_id,assistant_code,task_code,change_key,fingerprint,session_code,kind,resolved_at,record_json,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                params![change.change_id,change.assistant_code,change.task_code,change.change_key,fingerprint,change.session_code,format!("{:?}",change.kind),change.resolved_at,encode(&change)?,change.created_at]).map_err(storage)?;
            tx.commit().map_err(storage)?; Ok(change)
        })
    }
    fn scoped_pending_work_changes(
        &mut self,
        assistant: &str,
        user: &str,
    ) -> Result<Vec<AssistantWorkChange>, AssistantError> {
        let (assistant, user) = (assistant.to_owned(), user.to_owned());
        self.call(move |c| {
            let mut q=c.prepare("SELECT w.record_json FROM assistant_work_changes w JOIN workspace_session_links s ON s.session_id=w.session_code WHERE w.assistant_code=?1 AND s.user_code=?2 AND w.kind IN ('NeedsDecision','Blocked') AND w.resolved_at IS NULL ORDER BY w.created_at,w.change_id LIMIT 32").map_err(storage)?;
            q.query_map(params![assistant,user],|r|r.get::<_,String>(0)).map_err(storage)?.map(|r|decode(r.map_err(storage)?)).collect()
        })
    }
    fn scoped_recent_work_changes(
        &mut self,
        assistant: &str,
        user: &str,
    ) -> Result<Vec<AssistantWorkChange>, AssistantError> {
        let (assistant, user) = (assistant.to_owned(), user.to_owned());
        self.call(move |c| {
            let mut query = c.prepare("SELECT w.record_json FROM assistant_work_changes w JOIN workspace_session_links s ON s.session_id=w.session_code WHERE w.assistant_code=?1 AND s.user_code=?2 ORDER BY w.created_at DESC,w.change_id DESC LIMIT 32").map_err(storage)?;
            query.query_map(params![assistant, user], |row| row.get::<_, String>(0)).map_err(storage)?.map(|row| decode(row.map_err(storage)?)).collect()
        })
    }
    fn pending_work_changes(
        &mut self,
        assistant: &str,
    ) -> Result<Vec<AssistantWorkChange>, AssistantError> {
        let assistant = assistant.to_owned();
        self.call(move |c| {
            let mut query = c.prepare("SELECT record_json FROM assistant_work_changes WHERE assistant_code=?1 AND kind IN ('NeedsDecision','Blocked') AND resolved_at IS NULL ORDER BY created_at,change_id").map_err(storage)?;
            query.query_map([assistant], |r| r.get::<_,String>(0)).map_err(storage)?.map(|r|decode(r.map_err(storage)?)).collect()
        })
    }
    fn work_changes(
        &mut self,
        assistant: &str,
        task: &str,
    ) -> Result<Vec<AssistantWorkChange>, AssistantError> {
        let (assistant, task) = (assistant.to_owned(), task.to_owned());
        self.call(move |c| {
            let mut q = c.prepare("SELECT record_json FROM assistant_work_changes WHERE assistant_code=?1 AND task_code=?2 ORDER BY created_at,change_id").map_err(storage)?;
            q.query_map(params![assistant,task], |r| r.get::<_,String>(0)).map_err(storage)?.map(|r| decode(r.map_err(storage)?)).collect()
        })
    }
    fn work_change(
        &mut self,
        assistant: &str,
        id: &str,
    ) -> Result<AssistantWorkChange, AssistantError> {
        let (assistant, id) = (assistant.to_owned(), id.to_owned());
        self.call(move |c| {
            let json = c
                .query_row(
                    "SELECT record_json FROM assistant_work_changes WHERE assistant_code=?1 AND change_id=?2",
                    params![assistant, id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(storage)?;
            decode(json.ok_or(AssistantError::NotFound)?)
        })
    }
    fn resolve_work_change(
        &mut self,
        assistant: &str,
        id: &str,
        resolution: &str,
        evidence: &[String],
        now: i64,
    ) -> Result<AssistantWorkChange, AssistantError> {
        let (assistant, id, resolution, evidence) = (
            assistant.to_owned(),
            id.to_owned(),
            resolution.to_owned(),
            evidence.to_vec(),
        );
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let json = tx
                .query_row(
                    "SELECT record_json FROM assistant_work_changes WHERE assistant_code=?1 AND change_id=?2",
                    params![assistant, id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(storage)?;
            let mut change: AssistantWorkChange = decode(json.ok_or(AssistantError::NotFound)?)?;
            if change.resolved_at.is_some() {
                return Ok(change);
            }
            change.resolved_at = Some(now);
            change.resolution = Some(resolution.clone());
            change.resolution_evidence = evidence.clone();
            if let Some(notice) = &mut change.notification {
                notice.resolved_at = Some(now);
                notice.target["resolution"] = resolution.clone().into();
                notice.target["resolutionEvidence"] = serde_json::json!(evidence);
                // Preserve read/archive state; resolving is independent of reading.
                let persisted: Option<String> = tx
                    .query_row(
                        "SELECT record_json FROM platform_notifications WHERE notification_id=?1",
                        [&notice.id],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(storage)?;
                if let Some(json) = persisted {
                    let mut current: PlatformNotification = decode(json)?;
                    current.resolved_at = notice.resolved_at;
                    current.target = notice.target.clone();
                    tx.execute(
                        "UPDATE platform_notifications SET record_json=?2 WHERE notification_id=?1",
                        params![current.id, encode(&current)?],
                    )
                    .map_err(storage)?;
                }
            }
            tx.execute(
                "UPDATE assistant_work_changes SET resolved_at=?2,record_json=?3 WHERE change_id=?1",
                params![id, change.resolved_at, encode(&change)?],
            )
            .map_err(storage)?;
            tx.commit().map_err(storage)?;
            Ok(change)
        })
    }
    fn notify_work_change(
        &mut self,
        assistant: &str,
        id: &str,
        title: &str,
        body: &str,
        now: i64,
    ) -> Result<PlatformNotification, AssistantError> {
        let (assistant, id, title, body) = (
            assistant.to_owned(),
            id.to_owned(),
            title.to_owned(),
            body.to_owned(),
        );
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            let json = tx.query_row("SELECT record_json FROM assistant_work_changes WHERE assistant_code=?1 AND change_id=?2", params![assistant,id], |r| r.get(0)).optional().map_err(storage)?;
            let mut change: AssistantWorkChange = decode(json.ok_or(AssistantError::NotFound)?)?;
            // Receipt survives archive/deletion: replay never recreates a dismissed notice.
            if let Some(notice) = change.notification {
                if notice.title != title || notice.body != body {
                    return Err(AssistantError::Runtime("NOTIFICATION_CONTENT_CONFLICT: this changeId already has a notification with different title/body; inspect assistant_notification_get. The original notification was not changed or resent.".into()));
                }
                return Ok(notice);
            }
            if change.resolved_at.is_some() { return Err(AssistantError::Conflict); }
            validate_work_snapshot(&tx, &change)?;
            let notice = PlatformNotification {
                id: format!("work-change:{}",change.change_id), dedup_key: format!("work-change:{}",change.change_id),
                assistant_code: Some(assistant), title, body, category: format!("Work{:?}",change.kind),
                target: serde_json::json!({"changeId":change.change_id,"taskCode":change.task_code,"sessionCode":change.session_code,"sessionKind":"Assistant","changeKind":change.kind,"evidence":change.evidence,"requestedAction":change.requested_action}),
                read_at:None,resolved_at:None,archived_at:None,created_at:now,
            };
            let (target_session_code,candidate_code)=target_codes(&notice);
            tx.execute("INSERT INTO platform_notifications(notification_id,dedup_key,assistant_code,target_session_code,candidate_code,read_at,archived_at,record_json,created_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)", params![notice.id,notice.dedup_key,notice.assistant_code,target_session_code,candidate_code,notice.read_at,notice.archived_at,encode(&notice)?,now]).map_err(storage)?;
            change.notification = Some(notice.clone());
            tx.execute("UPDATE assistant_work_changes SET record_json=?2 WHERE change_id=?1", params![id,encode(&change)?]).map_err(storage)?;
            tx.commit().map_err(storage)?; Ok(notice)
        })
    }

    fn notifications(&mut self) -> Result<Vec<PlatformNotification>, AssistantError> {
        self.call(|c|{let mut q=c.prepare("SELECT record_json FROM platform_notifications ORDER BY created_at DESC LIMIT 500").map_err(storage)?;q.query_map([],|r|r.get::<_,String>(0)).map_err(storage)?.map(|r|decode(r.map_err(storage)?)).collect()})
    }
    fn notification(&mut self, id: &str) -> Result<Option<PlatformNotification>, AssistantError> {
        let id = id.to_owned();
        self.call(move |c| {
            let json: Option<String> = c
                .query_row(
                    "SELECT record_json FROM platform_notifications WHERE notification_id=?1",
                    [&id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(storage)?;
            json.map(decode).transpose()
        })
    }
    fn page_notifications(
        &mut self,
        query: &NotificationPageQuery,
    ) -> Result<(usize, Vec<PlatformNotification>), AssistantError> {
        let current = query.current.max(1);
        let size = query.size.clamp(1, 100);
        let assistant_code = query
            .assistant_code
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        let category = query
            .category
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_lowercase);
        let search = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_lowercase);
        let status = query.status;
        let resolved = query.resolved;
        let include_archived = query.include_archived;
        let status_code = match status {
            Some(NotificationPageStatus::Unread) => "unread",
            Some(NotificationPageStatus::Read) => "read",
            Some(NotificationPageStatus::Archived) => "archived",
            Some(NotificationPageStatus::All) | None => "all",
        };
        let skip = current.saturating_sub(1).saturating_mul(size);
        self.call(move |c| {
            let predicate = "
                (?1 IS NULL OR assistant_code = ?1)
                AND (
                    (?2 = 'archived' AND archived_at IS NOT NULL)
                    OR (?2 = 'unread' AND archived_at IS NULL AND read_at IS NULL)
                    OR (?2 = 'read' AND archived_at IS NULL AND read_at IS NOT NULL)
                    OR (?2 = 'all' AND (?3 OR archived_at IS NULL))
                )";
            let mut stmt = c
                .prepare(&format!(
                    "SELECT record_json FROM platform_notifications WHERE {predicate} ORDER BY created_at DESC, notification_id DESC"
                ))
                .map_err(storage)?;
            let rows = stmt
                .query_map(params![assistant_code, status_code, include_archived], |r| {
                    r.get::<_, String>(0)
                })
                .map_err(storage)?;
            let mut total = 0usize;
            let mut records = Vec::new();
            for row in rows {
                let notice: PlatformNotification = decode(row.map_err(storage)?)?;
                if let Some(target_category) = &category
                    && !notice.category.eq_ignore_ascii_case(target_category)
                {
                    continue;
                }
                if let Some(want_resolved) = resolved
                    && notice.resolved_at.is_some() != want_resolved
                {
                    continue;
                }
                if let Some(needle) = &search {
                    let matched = notice.title.to_lowercase().contains(needle)
                        || notice.body.to_lowercase().contains(needle)
                        || notice.category.to_lowercase().contains(needle)
                        || notice
                            .assistant_code
                            .as_deref()
                            .is_some_and(|code| code.to_lowercase().contains(needle));
                    if !matched {
                        continue;
                    }
                }
                if total >= skip && records.len() < size {
                    records.push(notice);
                }
                total += 1;
            }
            Ok((total, records))
        })
    }
    fn scoped_notifications(
        &mut self,
        assistant: &str,
        user: &str,
        id: Option<&str>,
        current: usize,
        size: usize,
        include_archived: bool,
    ) -> Result<(usize, Vec<PlatformNotification>), AssistantError> {
        let (assistant, user, id) = (assistant.to_owned(), user.to_owned(), id.map(str::to_owned));
        self.call(move |c| {
            let predicate = "n.assistant_code=?1 AND (EXISTS(SELECT 1 FROM workspace_session_links s WHERE s.session_id=n.target_session_code AND s.user_code=?2) OR EXISTS(SELECT 1 FROM collaboration_threads t WHERE t.session_id=n.target_session_code AND t.user_code=?2 AND t.owner_kind='ASSISTANT' AND t.owner_code=?1)) AND (?3 IS NULL OR n.notification_id=?3) AND (?4 OR n.archived_at IS NULL)";
            let from = "platform_notifications n";
            let total: i64 = c.query_row(&format!("SELECT COUNT(*) FROM {from} WHERE {predicate}"), params![assistant,user,id,include_archived], |r| r.get(0)).map_err(storage)?;
            let mut q = c.prepare(&format!("SELECT n.record_json FROM {from} WHERE {predicate} ORDER BY n.created_at DESC,n.notification_id DESC LIMIT ?5 OFFSET ?6")).map_err(storage)?;
            let records = q.query_map(params![assistant,user,id,include_archived,size as i64,((current-1)*size) as i64], |r| r.get::<_,String>(0)).map_err(storage)?.map(|r|decode(r.map_err(storage)?)).collect::<Result<Vec<_>,_>>()?;
            Ok((total as usize, records))
        })
    }
    fn update_notification(
        &mut self,
        id: &str,
        read: bool,
        archive: bool,
        now: i64,
    ) -> Result<(), AssistantError> {
        let id = id.to_owned();
        self.call(move |c| {
            let json: Option<String> = c
                .query_row(
                    "SELECT record_json FROM platform_notifications WHERE notification_id=?1",
                    [&id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(storage)?;
            let mut n: PlatformNotification = decode(json.ok_or(AssistantError::NotFound)?)?;
            n.read_at = (read || archive).then_some(now);
            n.archived_at = archive.then_some(now);
            c.execute(
                "UPDATE platform_notifications SET read_at=?3,archived_at=?4,record_json=?2 WHERE notification_id=?1",
                params![id, encode(&n)?, n.read_at, n.archived_at],
            )
            .map_err(storage)?;
            Ok(())
        })
    }
    fn update_notifications(
        &mut self,
        ids: &[String],
        archive: bool,
        now: i64,
    ) -> Result<usize, AssistantError> {
        let count = ids.len();
        if count == 0 {
            return Ok(0);
        }
        // Dynamic IN lists are expanded as numbered parameters in Rust.
        let placeholders = (1..=count)
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let values: Vec<rusqlite::types::Value> = ids
            .iter()
            .map(|id| rusqlite::types::Value::Text(id.clone()))
            .collect();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate).map_err(storage)?;
            let records = {
                let mut statement = tx
                    .prepare(&format!(
                        "SELECT record_json FROM platform_notifications WHERE notification_id IN ({placeholders})"
                    ))
                    .map_err(storage)?;
                statement
                    .query_map(rusqlite::params_from_iter(values.iter()), |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(storage)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(storage)?
            };
            if records.len() != count {
                return Err(AssistantError::NotFound);
            }
            for json in records {
                let mut notification: PlatformNotification = decode(json)?;
                // The list reads record_json, so the JSON and the scalar columns
                // must stay in sync. Mark-read must not resurrect a notification
                // archived concurrently.
                notification.read_at = notification.read_at.or(Some(now));
                if archive {
                    notification.archived_at = notification.archived_at.or(Some(now));
                }
                tx.execute(
                    "UPDATE platform_notifications SET read_at=?3,archived_at=?4,record_json=?2 WHERE notification_id=?1",
                    params![
                        notification.id,
                        encode(&notification)?,
                        notification.read_at,
                        notification.archived_at
                    ],
                )
                .map_err(storage)?;
            }
            tx.commit().map_err(storage)?;
            Ok(count)
        })
    }
    fn set_notifications_state(
        &mut self,
        ids: &[String],
        read: Option<bool>,
        archived: Option<bool>,
        now: i64,
    ) -> Result<usize, AssistantError> {
        let count = ids.len();
        if count == 0 {
            return Ok(0);
        }
        let placeholders = (1..=count)
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let values: Vec<rusqlite::types::Value> = ids
            .iter()
            .map(|id| rusqlite::types::Value::Text(id.clone()))
            .collect();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let records = {
                let mut statement = tx
                    .prepare(&format!(
                        "SELECT record_json FROM platform_notifications WHERE notification_id IN ({placeholders})"
                    ))
                    .map_err(storage)?;
                statement
                    .query_map(rusqlite::params_from_iter(values.iter()), |row| {
                        row.get::<_, String>(0)
                    })
                    .map_err(storage)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(storage)?
            };
            if records.len() != count {
                return Err(AssistantError::NotFound);
            }
            for json in records {
                let mut notification: PlatformNotification = decode(json)?;
                match read {
                    Some(true) => notification.read_at = notification.read_at.or(Some(now)),
                    Some(false) => notification.read_at = None,
                    None => {}
                }
                match archived {
                    Some(true) => {
                        notification.archived_at = notification.archived_at.or(Some(now));
                        if read.is_none() {
                            notification.read_at = notification.read_at.or(Some(now));
                        }
                    }
                    Some(false) => notification.archived_at = None,
                    None => {}
                }
                tx.execute(
                    "UPDATE platform_notifications SET read_at=?3,archived_at=?4,record_json=?2 WHERE notification_id=?1",
                    params![
                        notification.id,
                        encode(&notification)?,
                        notification.read_at,
                        notification.archived_at
                    ],
                )
                .map_err(storage)?;
            }
            tx.commit().map_err(storage)?;
            Ok(count)
        })
    }
    fn delete_notifications(&mut self, ids: &[String]) -> Result<usize, AssistantError> {
        let count = ids.len();
        if count == 0 {
            return Ok(0);
        }
        let placeholders = (1..=count)
            .map(|i| format!("?{i}"))
            .collect::<Vec<_>>()
            .join(",");
        let values: Vec<rusqlite::types::Value> = ids
            .iter()
            .map(|id| rusqlite::types::Value::Text(id.clone()))
            .collect();
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let deleted = tx
                .execute(
                    &format!(
                        "DELETE FROM platform_notifications WHERE notification_id IN ({placeholders})"
                    ),
                    rusqlite::params_from_iter(values.iter()),
                )
                .map_err(storage)?;
            if deleted != count {
                return Err(AssistantError::NotFound);
            }
            tx.commit().map_err(storage)?;
            Ok(deleted)
        })
    }
    fn delete_archived_notification(&mut self, id: &str) -> Result<(), AssistantError> {
        let id = id.to_owned();
        self.call(move |connection| {
            let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM platform_notifications WHERE notification_id=?1)",
                    [&id],
                    |row| row.get(0),
                )
                .map_err(storage)?;
            if !exists {
                return Err(AssistantError::NotFound);
            }
            let deleted = tx
                .execute(
                    "DELETE FROM platform_notifications WHERE notification_id=?1 AND archived_at IS NOT NULL",
                    [&id],
                )
                .map_err(storage)?;
            if deleted == 0 {
                return Err(AssistantError::Conflict);
            }
            tx.commit().map_err(storage)
        })
    }
    fn delete_archived_notifications(&mut self) -> Result<usize, AssistantError> {
        self.call(|connection| {
            let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let deleted = tx
                .execute(
                    "DELETE FROM platform_notifications WHERE archived_at IS NOT NULL",
                    [],
                )
                .map_err(storage)?;
            tx.commit().map_err(storage)?;
            Ok(deleted)
        })
    }
    fn resolve_notification(&mut self, id: &str, now: i64) -> Result<(), AssistantError> {
        let id = id.to_owned();
        self.call(move |connection| {
            let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let persisted: Option<String> = tx
                .query_row(
                    "SELECT record_json FROM platform_notifications WHERE notification_id=?1",
                    [&id],
                    |row| row.get(0),
                )
                .optional()
                .map_err(storage)?;
            if let Some(json) = persisted {
                let mut current: PlatformNotification = decode(json)?;
                if current.resolved_at.is_none() {
                    current.resolved_at = Some(now);
                    tx.execute(
                        "UPDATE platform_notifications SET record_json=?2 WHERE notification_id=?1",
                        params![current.id, encode(&current)?],
                    )
                    .map_err(storage)?;
                }
            }
            tx.commit().map_err(storage)
        })
    }
    fn resolve_notifications_by_dedup_prefix(
        &mut self,
        prefix: &str,
        now: i64,
    ) -> Result<(), AssistantError> {
        let pattern = format!("{prefix}%");
        self.call(move |connection| {
            let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let rows = {
                let mut stmt = tx
                    .prepare("SELECT notification_id, record_json FROM platform_notifications WHERE dedup_key LIKE ?1")
                    .map_err(storage)?;
                stmt.query_map([&pattern], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })
                .map_err(storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage)?
            };
            for (id, json) in rows {
                let mut current: PlatformNotification = decode(json)?;
                if current.resolved_at.is_none() {
                    current.resolved_at = Some(now);
                    tx.execute(
                        "UPDATE platform_notifications SET record_json=?2 WHERE notification_id=?1",
                        params![id, encode(&current)?],
                    )
                    .map_err(storage)?;
                }
            }
            tx.commit().map_err(storage)
        })
    }
    fn list_heartbeat_check_states(
        &mut self,
        assistant_code: &str,
    ) -> Result<Vec<AssistantHeartbeatCheckState>, AssistantError> {
        let assistant_code = assistant_code.to_owned();
        self.call(move |connection| {
            let mut query = connection
                .prepare(
                    "SELECT assistant_code, check_id, last_checked_at, last_outcome, last_duration_ms, last_summary, last_error, last_triggered_fingerprint, last_error_fingerprint, active_error_notification_id, consecutive_failures, updated_at
                     FROM assistant_heartbeat_check_states
                     WHERE assistant_code=?1
                     ORDER BY check_id",
                )
                .map_err(storage)?;
            query
                .query_map([assistant_code], row_to_heartbeat_check_state)
                .map_err(storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage)
        })
    }
    fn get_heartbeat_check_state(
        &mut self,
        assistant_code: &str,
        check_id: &str,
    ) -> Result<Option<AssistantHeartbeatCheckState>, AssistantError> {
        let (assistant_code, check_id) = (assistant_code.to_owned(), check_id.to_owned());
        self.call(move |connection| {
            connection
                .query_row(
                    "SELECT assistant_code, check_id, last_checked_at, last_outcome, last_duration_ms, last_summary, last_error, last_triggered_fingerprint, last_error_fingerprint, active_error_notification_id, consecutive_failures, updated_at
                     FROM assistant_heartbeat_check_states
                     WHERE assistant_code=?1 AND check_id=?2",
                    params![assistant_code, check_id],
                    row_to_heartbeat_check_state,
                )
                .optional()
                .map_err(storage)
        })
    }
    fn save_heartbeat_check_state(
        &mut self,
        state: &AssistantHeartbeatCheckState,
    ) -> Result<(), AssistantError> {
        let state = state.clone();
        self.call(move |connection| {
            let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            tx.execute(
                "INSERT INTO assistant_heartbeat_check_states (
                     assistant_code, check_id, last_checked_at, last_outcome, last_duration_ms,
                     last_summary, last_error, last_triggered_fingerprint, last_error_fingerprint,
                     active_error_notification_id, consecutive_failures, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(assistant_code, check_id) DO UPDATE SET
                     last_checked_at = excluded.last_checked_at,
                     last_outcome = excluded.last_outcome,
                     last_duration_ms = excluded.last_duration_ms,
                     last_summary = excluded.last_summary,
                     last_error = excluded.last_error,
                     last_triggered_fingerprint = excluded.last_triggered_fingerprint,
                     last_error_fingerprint = excluded.last_error_fingerprint,
                     active_error_notification_id = excluded.active_error_notification_id,
                     consecutive_failures = excluded.consecutive_failures,
                     updated_at = excluded.updated_at",
                params![
                    state.assistant_code,
                    state.check_id,
                    state.last_checked_at,
                    state
                        .last_outcome
                        .map(HeartbeatCheckOutcome::as_storage_str),
                    state.last_duration_ms,
                    state.last_summary,
                    state.last_error,
                    state.last_triggered_fingerprint,
                    state.last_error_fingerprint,
                    state.active_error_notification_id,
                    i64::from(state.consecutive_failures),
                    state.updated_at,
                ],
            )
            .map_err(storage)?;
            tx.commit().map_err(storage)
        })
    }
    fn get_session_recovery_state(
        &mut self,
        target_kind: SessionRecoveryTargetKind,
        target_id: &str,
    ) -> Result<Option<SessionRecoveryState>, AssistantError> {
        let kind = target_kind.as_storage_str().to_owned();
        let target_id = target_id.to_owned();
        self.call(move |connection| {
            connection
                .query_row(
                    "SELECT target_kind, target_id, assistant_code, origin_failed_run_id,
                            last_failed_run_id, last_recovery_run_id, attempt_count,
                            first_failed_at, last_attempt_at, next_retry_at,
                            last_error, exhausted_at, updated_at
                     FROM assistant_session_recovery_states
                     WHERE target_kind = ?1 AND target_id = ?2",
                    params![kind, target_id],
                    row_to_session_recovery_state,
                )
                .optional()
                .map_err(storage)
        })
    }
    fn save_session_recovery_state(
        &mut self,
        state: &SessionRecoveryState,
    ) -> Result<(), AssistantError> {
        let state = state.clone();
        self.call(move |connection| {
            let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            tx.execute(
                "INSERT INTO assistant_session_recovery_states (
                     target_kind, target_id, assistant_code, origin_failed_run_id,
                     last_failed_run_id, last_recovery_run_id, attempt_count,
                     first_failed_at, last_attempt_at, next_retry_at,
                     last_error, exhausted_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(target_kind, target_id) DO UPDATE SET
                     assistant_code = excluded.assistant_code,
                     origin_failed_run_id = excluded.origin_failed_run_id,
                     last_failed_run_id = excluded.last_failed_run_id,
                     last_recovery_run_id = excluded.last_recovery_run_id,
                     attempt_count = excluded.attempt_count,
                     first_failed_at = excluded.first_failed_at,
                     last_attempt_at = excluded.last_attempt_at,
                     next_retry_at = excluded.next_retry_at,
                     last_error = excluded.last_error,
                     exhausted_at = excluded.exhausted_at,
                     updated_at = excluded.updated_at",
                params![
                    state.target_kind.as_storage_str(),
                    state.target_id,
                    state.assistant_code,
                    state.origin_failed_run_id,
                    state.last_failed_run_id,
                    state.last_recovery_run_id,
                    i64::from(state.attempt_count),
                    state.first_failed_at,
                    state.last_attempt_at,
                    state.next_retry_at,
                    state.last_error,
                    state.exhausted_at,
                    state.updated_at,
                ],
            )
            .map_err(storage)?;
            tx.commit().map_err(storage)
        })
    }
    fn delete_session_recovery_state(
        &mut self,
        target_kind: SessionRecoveryTargetKind,
        target_id: &str,
    ) -> Result<(), AssistantError> {
        let kind = target_kind.as_storage_str().to_owned();
        let target_id = target_id.to_owned();
        self.call(move |connection| {
            connection
                .execute(
                    "DELETE FROM assistant_session_recovery_states WHERE target_kind = ?1 AND target_id = ?2",
                    params![kind, target_id],
                )
                .map_err(storage)?;
            Ok(())
        })
    }
    fn prune_session_recovery_states(
        &mut self,
        older_than_ms: i64,
    ) -> Result<usize, AssistantError> {
        self.call(move |connection| {
            connection
                .execute(
                    "DELETE FROM assistant_session_recovery_states WHERE updated_at < ?1",
                    [older_than_ms],
                )
                .map_err(storage)
        })
    }
}

fn row_to_session_recovery_state(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<SessionRecoveryState> {
    let kind_raw: String = row.get(0)?;
    let target_kind = SessionRecoveryTargetKind::from_storage_str(&kind_raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unknown SessionRecoveryTargetKind: {kind_raw}"),
            )),
        )
    })?;
    Ok(SessionRecoveryState {
        target_kind,
        target_id: row.get(1)?,
        assistant_code: row.get(2)?,
        origin_failed_run_id: row.get(3)?,
        last_failed_run_id: row.get(4)?,
        last_recovery_run_id: row.get(5)?,
        attempt_count: u32::try_from(row.get::<_, i64>(6)?.max(0)).unwrap_or(0),
        first_failed_at: row.get(7)?,
        last_attempt_at: row.get(8)?,
        next_retry_at: row.get(9)?,
        last_error: row.get(10)?,
        exhausted_at: row.get(11)?,
        updated_at: row.get(12)?,
    })
}

impl SqliteAssistantRepository {
    fn schedule_heartbeats_filtered(
        &mut self,
        now: i64,
        allowed_codes: Option<Vec<String>>,
    ) -> Result<(), AssistantError> {
        self.call(move |c| {
            let tx = business_transaction(c, rusqlite::TransactionBehavior::Immediate)
                .map_err(storage)?;
            let rows = {
                let mut q = tx
                    .prepare("SELECT assistant_code,heartbeat_minutes,next_heartbeat_at FROM assistants WHERE enabled=1 AND next_heartbeat_at<=?1")
                    .map_err(storage)?;
                q.query_map([now], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, u32>(1)?,
                        r.get::<_, i64>(2)?,
                    ))
                })
                .map_err(storage)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(storage)?
            };
            for (code, cadence, scheduled) in rows {
                if let Some(allowed) = &allowed_codes
                    && !allowed.iter().any(|candidate| candidate == &code) {
                        continue;
                    }
                let busy: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM assistant_events WHERE assistant_code=?1 AND source='Heartbeat' AND status IN ('Queued','Running'))",
                        [&code],
                        |r| r.get(0),
                    )
                    .map_err(storage)?;
                if !busy {
                    let e = AssistantEvent {
                        event_id: eliteforge_agent_core::SessionRecord::new("").id,
                        assistant_code: code.clone(),
                        source: AssistantEventSource::Heartbeat,
                        dedup_key: format!("heartbeat:{code}:{scheduled}"),
                        session_code: None,
                        task_code: None,
                        workspace_code: None,
                        payload: serde_json::json!({"scheduledAt": scheduled}),
                        status: AssistantEventStatus::Queued,
                        available_at: now,
                        lease_until: None,
                        lease_token: None,
                        attempts: 0,
                        result: None,
                        created_at: now,
                    };
                    tx.execute(
                        "INSERT INTO assistant_events(event_id,assistant_code,dedup_key,source,status,available_at,record_json) VALUES(?1,?2,?3,'Heartbeat','Queued',?4,?5)",
                        params![e.event_id, code, e.dedup_key, now, encode(&e)?],
                    )
                    .map_err(storage)?;
                    prune_completed_heartbeat_events(&tx, Some(&code))?;
                }
                tx.execute(
                    "UPDATE assistants SET next_heartbeat_at=?2 WHERE assistant_code=?1",
                    params![code, now + i64::from(cadence) * 60000],
                )
                .map_err(storage)?;
            }
            tx.commit().map_err(storage)
        })
    }
}

fn row_to_heartbeat_check_state(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<AssistantHeartbeatCheckState> {
    let outcome: Option<String> = row.get(3)?;
    let failures: i64 = row.get(10)?;
    Ok(AssistantHeartbeatCheckState {
        assistant_code: row.get(0)?,
        check_id: row.get(1)?,
        last_checked_at: row.get(2)?,
        last_outcome: outcome
            .as_deref()
            .and_then(HeartbeatCheckOutcome::from_storage_str),
        last_duration_ms: row.get(4)?,
        last_summary: row.get(5)?,
        last_error: row.get(6)?,
        last_triggered_fingerprint: row.get(7)?,
        last_error_fingerprint: row.get(8)?,
        active_error_notification_id: row.get(9)?,
        consecutive_failures: u32::try_from(failures.max(0)).unwrap_or(u32::MAX),
        updated_at: row.get(11)?,
    })
}

#[cfg(test)]
mod notification_tests {
    use super::*;

    fn test_repo() -> (SqliteAssistantRepository, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "tron-notif-test-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let db_path = dir.join("test.db");
        let conn = rusqlite::Connection::open(&db_path).expect("open db");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS platform_notifications (
                notification_id TEXT PRIMARY KEY,
                dedup_key TEXT NOT NULL UNIQUE,
                assistant_code TEXT,
                target_session_code TEXT,
                candidate_code TEXT,
                read_at INTEGER,
                archived_at INTEGER,
                record_json TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );",
        )
        .expect("create table");
        drop(conn);
        let repo =
            SqliteAssistantRepository::connect(db_path.to_str().expect("utf8 path"))
                .expect("connect repo");
        (repo, dir)
    }

    fn notice(
        id: &str,
        assistant_code: Option<&str>,
        title: &str,
        body: &str,
        category: &str,
        created_at: i64,
    ) -> PlatformNotification {
        PlatformNotification {
            id: id.into(),
            dedup_key: format!("dedup:{id}"),
            assistant_code: assistant_code.map(str::to_owned),
            title: title.into(),
            body: body.into(),
            category: category.into(),
            target: serde_json::json!({}),
            read_at: None,
            resolved_at: None,
            archived_at: None,
            created_at,
        }
    }

    #[test]
    fn notification_page_get_update_and_delete_round_trip() {
        let (mut repo, dir) = test_repo();
        repo.notify(&notice("n1", Some("a1"), "MCP Ready", "Server online", "mcp", 100))
            .expect("insert n1");
        repo.notify(&notice("n2", Some("a1"), "MCP Error", "Timeout", "mcp", 200))
            .expect("insert n2");
        repo.notify(&notice("n3", Some("a2"), "Build Done", "Artifact ready", "task", 300))
            .expect("insert n3");

        repo.update_notification("n2", true, false, 250)
            .expect("mark n2 read");
        repo.resolve_notification("n2", 260).expect("resolve n2");
        repo.update_notification("n3", true, true, 350)
            .expect("archive n3");

        // Direct get works for archived notifications too.
        let fetched = repo
            .notification("n3")
            .expect("get n3")
            .expect("n3 exists");
        assert!(fetched.read_at.is_some());
        assert!(fetched.archived_at.is_some());
        assert!(repo.notification("missing").expect("get missing").is_none());

        // Default page excludes archived.
        let (total, records) = repo
            .page_notifications(&NotificationPageQuery {
                current: 1,
                size: 20,
                search: None,
                status: None,
                category: None,
                assistant_code: None,
                resolved: None,
                include_archived: false,
            })
            .expect("page default");
        assert_eq!(total, 2);
        assert_eq!(
            records.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
            vec!["n2", "n1"]
        );

        // Include archived.
        let (total, _) = repo
            .page_notifications(&NotificationPageQuery {
                current: 1,
                size: 1,
                search: None,
                status: Some(NotificationPageStatus::All),
                category: None,
                assistant_code: None,
                resolved: None,
                include_archived: true,
            })
            .expect("page all with archived");
        assert_eq!(total, 3);

        // Status + category + resolved + search filters.
        let (total, records) = repo
            .page_notifications(&NotificationPageQuery {
                current: 1,
                size: 20,
                search: Some("timeout".into()),
                status: Some(NotificationPageStatus::Read),
                category: Some("MCP".into()),
                assistant_code: Some("a1".into()),
                resolved: Some(true),
                include_archived: false,
            })
            .expect("page filtered");
        assert_eq!(total, 1);
        assert_eq!(records[0].id, "n2");

        // Archived status.
        let (total, records) = repo
            .page_notifications(&NotificationPageQuery {
                current: 1,
                size: 20,
                search: None,
                status: Some(NotificationPageStatus::Archived),
                category: None,
                assistant_code: None,
                resolved: None,
                include_archived: false,
            })
            .expect("page archived");
        assert_eq!(total, 1);
        assert_eq!(records[0].id, "n3");

        // Unarchived delete fails with Conflict; archived delete succeeds.
        assert!(matches!(
            repo.delete_archived_notification("n1"),
            Err(AssistantError::Conflict)
        ));
        repo.delete_archived_notification("n3")
            .expect("delete archived n3");
        assert!(repo.notification("n3").expect("n3 gone").is_none());

        // Batch state updates: mark read/unread, archive/unarchive.
        assert_eq!(
            repo.set_notifications_state(&["n1".into(), "n2".into()], Some(true), Some(true), 400)
                .expect("batch archive"),
            2
        );
        let n1 = repo.notification("n1").expect("get n1").expect("n1 exists");
        assert!(n1.read_at.is_some());
        assert!(n1.archived_at.is_some());
        assert_eq!(
            repo.set_notifications_state(&["n1".into()], Some(false), Some(false), 450)
                .expect("unarchive and mark unread"),
            1
        );
        let n1 = repo.notification("n1").expect("get n1").expect("n1 exists");
        assert!(n1.read_at.is_none());
        assert!(n1.archived_at.is_none());

        // Missing ID rolls back atomically.
        assert!(matches!(
            repo.delete_notifications(&["n1".into(), "missing".into()]),
            Err(AssistantError::NotFound)
        ));
        assert!(repo.notification("n1").expect("n1 still exists").is_some());

        // Direct delete removes unarchived notification without archiving first.
        assert_eq!(
            repo.delete_notifications(&["n1".into()])
                .expect("direct delete unarchived n1"),
            1
        );
        assert!(repo.notification("n1").expect("n1 gone").is_none());

        // Remaining archived notification can be cleared by delete_archived_notifications.
        assert_eq!(
            repo.delete_archived_notifications()
                .expect("delete all archived"),
            1
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
