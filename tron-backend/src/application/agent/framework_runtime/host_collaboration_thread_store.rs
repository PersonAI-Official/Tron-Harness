//! Session-keyed collaboration metadata and completion outbox.
//! The session_id is the Framework native identity; there is no separate Thread ID.
use super::*;
use crate::adapters::outbound::persistence::sqlite::in_lists::InList;
use crate::domain::agent::{AgentCollaborationOwner, AgentExecutionScope};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ThreadRecord {
    pub summary: fw::ThreadSummary,
    pub workspace_code: String,
    pub user_code: Option<String>,
    pub agent_code: String,
    pub owner: AgentCollaborationOwner,
    pub initiator_agent_code: Option<String>,
    pub origin_session_code: String,
    pub execution_scope: AgentExecutionScope,
    pub completion: Option<Completion>,
    pub closed: bool,
    pub feedback_pending: bool,
    pub revision: u64,
    pub run_admitted_at_ms: u64,
    pub execution_sequence: u64,
    pub resumed_interaction_id: Option<fw::RunId>,
}
impl ThreadRecord {
    pub fn authorized(&self, context: &AgentRunContext) -> bool {
        let owner = owner(context);
        self.authorized_owner(
            &context.workspace_code,
            context.user_code.as_deref(),
            &owner,
        )
    }
    pub fn authorized_owner(
        &self,
        workspace: &str,
        user: Option<&str>,
        owner: &AgentCollaborationOwner,
    ) -> bool {
        self.workspace_code == workspace
            && self.user_code.as_deref() == user
            && self.owner.kind == owner.kind
            && self.owner.code == owner.code
    }
}
pub(in crate::application::agent::framework_runtime::host) fn owner(
    context: &AgentRunContext,
) -> AgentCollaborationOwner {
    context
        .collaboration_owner
        .clone()
        .unwrap_or_else(|| AgentCollaborationOwner {
            kind: "USER".into(),
            code: context.user_code.clone().unwrap_or_else(|| "system".into()),
            origin_session_code: context.conversation_code.clone(),
            task_code: context.execution_scope.task_code.clone(),
        })
}
fn state_error(error: impl std::fmt::Display) -> fw::StateError {
    fw::StateError::Backend(error.to_string())
}
/// Scalar mirror of `summary.status`, stored next to the record for filtering.
fn status_code(record: &ThreadRecord) -> String {
    serde_json::to_value(&record.summary.status)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
impl FrameworkHost {
    pub(super) async fn running_thread_ids(&self) -> Result<Vec<String>, fw::AgentError> {
        self.shared_database()
            .await?
            .call_read(|connection| {
                let mut query = connection
                    .prepare(
                        "SELECT session_id FROM collaboration_threads \
                         WHERE status='Running' ORDER BY session_id",
                    )
                    .map_err(state_error)?;
                query
                    .query_map([], |row| row.get(0))
                    .map_err(state_error)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(state_error)
            })
            .await
            .map_err(failure)
    }
    /// Running Threads whose originating chat session is one of `origins`.
    /// Session management uses this to stop the Threads a session spawned.
    pub(super) async fn running_thread_ids_for_origins(
        &self,
        origins: &[String],
    ) -> Result<Vec<String>, fw::AgentError> {
        if origins.is_empty() {
            return Ok(vec![]);
        }
        let origins = origins.to_vec();
        let list = InList::new(1, origins.iter().map(String::as_str));
        let sql = format!(
            "SELECT session_id FROM collaboration_threads \
             WHERE status='Running' AND origin_session_code IN ({}) ORDER BY session_id",
            list.placeholders()
        );
        self.shared_database()
            .await?
            .call_read(move |connection| {
                let mut query = connection.prepare(&sql).map_err(state_error)?;
                query
                    .query_map(list.params(), |row| row.get(0))
                    .map_err(state_error)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(state_error)
            })
            .await
            .map_err(failure)
    }
    /// Distinct origins from `origins` that still have a running Thread.
    pub(super) async fn running_thread_origins_for_sessions(
        &self,
        origins: &[String],
    ) -> Result<Vec<String>, fw::AgentError> {
        if origins.is_empty() {
            return Ok(vec![]);
        }
        let origins = origins.to_vec();
        let list = InList::new(1, origins.iter().map(String::as_str));
        let sql = format!(
            "SELECT DISTINCT origin_session_code FROM collaboration_threads \
             WHERE status='Running' AND origin_session_code IN ({})",
            list.placeholders()
        );
        self.shared_database()
            .await?
            .call_read(move |connection| {
                let mut query = connection.prepare(&sql).map_err(state_error)?;
                query
                    .query_map(list.params(), |row| row.get(0))
                    .map_err(state_error)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(state_error)
            })
            .await
            .map_err(failure)
    }
    pub(super) async fn thread_records_by_ids(
        &self,
        ids: &[String],
    ) -> Result<Vec<ThreadRecord>, fw::AgentError> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let ids = ids.to_vec();
        let list = InList::new(1, ids.iter().map(String::as_str));
        let sql = format!(
            "SELECT record_json FROM collaboration_threads \
             WHERE session_id IN ({}) ORDER BY session_id",
            list.placeholders()
        );
        self.shared_database()
            .await?
            .call_read(move |connection| {
                let mut query = connection.prepare(&sql).map_err(state_error)?;
                query
                    .query_map(list.params(), |row| row.get::<_, String>(0))
                    .map_err(state_error)?
                    .map(|row| {
                        serde_json::from_str(&row.map_err(state_error)?).map_err(state_error)
                    })
                    .collect()
            })
            .await
            .map_err(failure)
    }
    pub(super) async fn thread_records(&self) -> Result<Vec<ThreadRecord>, fw::AgentError> {
        self.shared_database()
            .await?
            .call(|connection| {
                let mut query = connection
                    .prepare("SELECT record_json FROM collaboration_threads ORDER BY session_id")
                    .map_err(state_error)?;
                let rows = query
                    .query_map([], |row| row.get::<_, String>(0))
                    .map_err(state_error)?;
                rows.map(|row| {
                    serde_json::from_str::<ThreadRecord>(&row.map_err(state_error)?)
                        .map_err(state_error)
                })
                .collect()
            })
            .await
            .map_err(failure)
    }
    pub(super) async fn thread_record(
        &self,
        id: &str,
    ) -> Result<Option<ThreadRecord>, fw::AgentError> {
        let id = id.to_owned();
        self.shared_database()
            .await?
            .call(move |connection| {
                let value = connection
                    .query_row(
                        "SELECT record_json FROM collaboration_threads WHERE session_id=?1",
                        [id],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(state_error)?;
                value
                    .map(|value| serde_json::from_str::<ThreadRecord>(&value).map_err(state_error))
                    .transpose()
            })
            .await
            .map_err(failure)
    }
    /// Insert or compare-and-set the thread row. The scalar `revision` column
    /// is the CAS token; `status` and `origin_session_code` mirror the record.
    pub(super) async fn persist_thread(
        &self,
        record: &mut ThreadRecord,
        create: bool,
    ) -> Result<(), fw::AgentError> {
        let mut next = record.clone();
        next.revision = if create {
            0
        } else {
            record
                .revision
                .checked_add(1)
                .ok_or_else(|| failure("thread revision overflow"))?
        };
        let value = serde_json::to_string(&next).map_err(failure)?;
        let id = next.summary.session_id.clone();
        let scope = next.workspace_code.clone();
        let user = next.user_code.clone();
        let kind = next.owner.kind.clone();
        let code = next.owner.code.clone();
        let status = status_code(&next);
        let origin = next.origin_session_code.clone();
        let revision = record.revision;
        let next_revision = next.revision;
        let feedback = if next.feedback_pending {
            next.completion.as_ref().and_then(|(status, result)| {
                next.summary.latest_run_id.map(|run_id| ThreadFeedback {
                    event_key: format!(
                        "thread:{}:{}:{}:finished",
                        next.summary.session_id, run_id, next.execution_sequence
                    ),
                    owner: next.owner.clone(),
                    session_id: next.summary.session_id.clone(),
                    origin_session_code: next.origin_session_code.clone(),
                    initiator_agent_code: next.initiator_agent_code.clone(),
                    status: status.clone(),
                    result: result.as_ref().ok().cloned(),
                    error: result.as_ref().err().cloned(),
                    child_run_id: None,
                })
            })
        } else {
            None
        };
        let feedback = feedback
            .map(|feedback| {
                serde_json::to_string(&feedback)
                    .map(|value| (feedback.event_key, feedback.session_id, value))
            })
            .transpose()
            .map_err(failure)?;
        let database = self.shared_database().await?;
        database.transaction(async {
        database.call(move |connection| {
            let changed = if create {
                connection.execute(
                    "INSERT INTO collaboration_threads(session_id,workspace_code,user_code,owner_kind,owner_code,status,origin_session_code,revision,record_json,updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                    rusqlite::params![id,scope,user,kind,code,status,origin,next_revision,value,now_ms()],
                )
            } else {
                connection.execute(
                    "UPDATE collaboration_threads SET status=?2, origin_session_code=?3, revision=?4, record_json=?5, updated_at=?6 WHERE session_id=?1 AND revision=?7",
                    rusqlite::params![id,status,origin,next_revision,value,now_ms(),revision],
                )
            }.map_err(state_error)?;
            if changed != 1 { return Err(fw::StateError::Conflict); }
            if let Some((event_key,session_id,payload)) = feedback {
                connection.execute(
                    "INSERT INTO collaboration_thread_feedback(event_key,session_id,payload_json,created_at) VALUES (?1,?2,?3,?4) ON CONFLICT DO NOTHING",
                    rusqlite::params![event_key,session_id,payload,now_ms()],
                ).map_err(state_error)?;
            }
            Ok(())
        }).await.map_err(state_error)
        }).await?;
        *record = next;
        Ok(())
    }
}
