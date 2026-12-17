use super::{ShortTermMemoryService, native_service::error};
use crate::adapters::outbound::persistence::sqlite::framework_storage::blocking;
use crate::domain::short_term_memory::ShortTermMemoryError;
use eliteforge_agent_core as fw;
use serde_json::Value;

pub struct SavedContextAssembly {
    pub sequence: u64,
    pub recorded_at: u64,
    pub report: fw::ContextAssemblyReport,
    pub budget_breakdown: Value,
}
pub struct ContextAssemblyErrorDescriptor {
    pub code: &'static str,
    pub message_key: &'static str,
}
pub fn context_assembly_error_descriptor(
    error: &ShortTermMemoryError,
) -> ContextAssemblyErrorDescriptor {
    let (code, message_key) = match error {
        ShortTermMemoryError::SessionNotFound => {
            ("101041001", "tron.chat.context_assembly_not_found")
        }
        ShortTermMemoryError::GoalInvalid => {
            ("101041002", "tron.chat.context_assembly_request_invalid")
        }
        _ => ("101041003", "tron.chat.context_assembly_read_failed"),
    };
    ContextAssemblyErrorDescriptor { code, message_key }
}
impl ShortTermMemoryService {
    /// The context snapshot at `sequence`, or the newest one of the session.
    /// A snapshot taken before a turn was deleted no longer describes the
    /// model context, so it is reported as absent.
    pub(crate) async fn context_snapshot(
        &self,
        id: &str,
        sequence: Option<u64>,
    ) -> Result<Option<super::snapshot_blobs::ContextSnapshot>, ShortTermMemoryError> {
        if sequence == Some(0) {
            return Err(ShortTermMemoryError::GoalInvalid);
        }
        let db = self.host.shared_database().await.map_err(error)?;
        let snapshot = match sequence {
            Some(sequence) => {
                super::snapshot_blobs::snapshot_at_sequence(&db, id, sequence).await
            }
            None => super::snapshot_blobs::latest_snapshot(&db, id).await,
        }
        .map_err(error)?;
        let Some(snapshot) = snapshot else {
            return Ok(None);
        };
        let deleted: Vec<String> = self
            .framework()
            .await?
            .history()
            .map_err(|_| ShortTermMemoryError::StorageFailure)?
            .deleted_runs(id)
            .await
            .map_err(error)?
            .into_iter()
            .map(|run| run.to_string())
            .collect();
        if !same_deleted_runs(&snapshot, &deleted) {
            return Ok(None);
        }
        Ok(Some(snapshot))
    }
    pub fn saved_context_assembly(
        &self,
        id: &str,
        sequence: Option<u64>,
    ) -> Result<Option<SavedContextAssembly>, ShortTermMemoryError> {
        self.ensure_session(id)?;
        blocking(async {
            let Some(snapshot) = self.context_snapshot(id, sequence).await? else {
                return Ok(None);
            };
            let report = serde_json::from_value(snapshot.payload["contextReport"].clone())
                .map_err(|_| ShortTermMemoryError::StorageFailure)?;
            Ok(Some(SavedContextAssembly {
                sequence: snapshot.sequence,
                recorded_at: snapshot.sequence,
                report,
                budget_breakdown: snapshot.budget_breakdown,
            }))
        })
    }
}

/// Whether the session's deleted turns are exactly the ones the snapshot saw
/// when it was taken; otherwise a history edit happened after it.
fn same_deleted_runs(
    snapshot: &super::snapshot_blobs::ContextSnapshot,
    deleted_runs: &[String],
) -> bool {
    let mut recorded = super::snapshot_blobs::snapshot_deleted_runs(snapshot);
    let mut current = deleted_runs.to_vec();
    recorded.sort();
    current.sort();
    recorded == current
}
