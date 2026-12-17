//! Product run history is a projection of Framework run records; Tron keeps
//! only the business scope (workspace link) of each run's session.
use super::framework_storage::blocking;
use crate::{
    application::agent::{AgentRunHistoryRepository, FrameworkHost},
    domain::agent::{AgentRunHistoryError, AgentRunHistoryRecord, AgentRunStatus},
};
use eliteforge_agent_core as fw;

/// Maintenance loops never appear in the product run history.
const SUMMARY_KIND: &str = "SUMMARY";

pub struct SqliteAgentRunRepository {
    host: FrameworkHost,
}

/// Business scope of one chat session, read from its workspace link.
#[derive(Clone)]
struct Scope {
    session_id: String,
    workspace_code: String,
    user_code: Option<String>,
    task_code: Option<String>,
}

impl SqliteAgentRunRepository {
    pub fn connect(path: &str) -> Result<Self, AgentRunHistoryError> {
        let host = if path == ":memory:" {
            FrameworkHost::temporary(None).map_err(|_| AgentRunHistoryError::StorageFailure)?
        } else {
            FrameworkHost::persistent(path, None)
        };
        Self::with_host(host)
    }
    pub fn with_host(host: FrameworkHost) -> Result<Self, AgentRunHistoryError> {
        blocking(host.storage_framework()).map_err(|_| AgentRunHistoryError::StorageFailure)?;
        Ok(Self { host })
    }

    /// Links in session code order, narrowed to one session when requested.
    async fn scopes(&self, session: Option<&str>) -> Result<Vec<Scope>, AgentRunHistoryError> {
        let session = session.map(str::to_owned);
        self.host
            .shared_database()
            .await
            .map_err(|_| AgentRunHistoryError::StorageFailure)?
            .call_read(
                move |connection| -> Result<Vec<Scope>, AgentRunHistoryError> {
                    let mut query = connection
                        .prepare(
                            "SELECT session_id, workspace_code, user_code, task_code
                             FROM workspace_session_links
                             WHERE (?1 IS NULL OR session_id = ?1)
                             ORDER BY session_id",
                        )
                        .map_err(|_| AgentRunHistoryError::StorageFailure)?;
                    query
                        .query_map([session], |row| {
                            Ok(Scope {
                                session_id: row.get(0)?,
                                workspace_code: row.get(1)?,
                                user_code: row.get(2)?,
                                task_code: row.get(3)?,
                            })
                        })
                        .map_err(|_| AgentRunHistoryError::StorageFailure)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| AgentRunHistoryError::StorageFailure)
                },
            )
            .await
            .map_err(|_| AgentRunHistoryError::StorageFailure)
    }

    /// Runs of every scoped session in turn, or one identified run. One batch
    /// history read supplies the model identity of each run's last step.
    async fn project(
        &self,
        session: Option<&str>,
        run_id: Option<fw::RunId>,
    ) -> Result<Vec<AgentRunHistoryRecord>, AgentRunHistoryError> {
        let framework = self
            .host
            .storage_framework()
            .await
            .map_err(|_| AgentRunHistoryError::StorageFailure)?;
        let runs = framework
            .runs()
            .map_err(|_| AgentRunHistoryError::StorageFailure)?;
        let history = framework
            .history()
            .map_err(|_| AgentRunHistoryError::StorageFailure)?;
        let mut selected: Vec<(Scope, fw::ManagedRun)> = Vec::new();
        for scope in self.scopes(session).await? {
            let session_runs = runs
                .list(&scope.session_id)
                .await
                .map_err(|_| AgentRunHistoryError::StorageFailure)?;
            selected.extend(
                session_runs
                    .into_iter()
                    .filter(|run| run.kind != SUMMARY_KIND && run_id.is_none_or(|id| id == run.id))
                    .map(|run| (scope.clone(), run)),
            );
        }
        let models = history
            .latest_step_models(&selected.iter().map(|(_, run)| run.id).collect::<Vec<_>>())
            .await
            .map_err(|_| AgentRunHistoryError::StorageFailure)?;
        Ok(selected
            .into_iter()
            .zip(models)
            .map(|((scope, run), model)| record(&scope, run, model.map(|model| model.model)))
            .collect())
    }
}

/// Stable display id derived from the run identity, newest-first tie breaker.
fn display_id(run: fw::RunId) -> i64 {
    i64::try_from(run.as_u128() & 0x7FFF_FFFF_FFFF_FFFF).unwrap_or_default()
}

fn tokens(value: u64) -> Option<u32> {
    Some(u32::try_from(value).unwrap_or(u32::MAX))
}

/// The product record of one Framework run.
fn record(scope: &Scope, run: fw::ManagedRun, model_code: Option<String>) -> AgentRunHistoryRecord {
    use fw::ManagedRunStatus as Status;
    let result = run.result.as_ref();
    let limit_error = match result.map(|result| result.status.clone()) {
        Some(fw::RunStatus::StepLimit) => Some(("step_limit", "AGENT_MAX_STEPS_EXCEEDED")),
        Some(fw::RunStatus::ToolCallLimit) => Some(("tool_call_limit", "AGENT_MAX_TOOL_CALLS_EXCEEDED")),
        _ => None,
    };
    let awaiting_input = run.status == Status::AwaitingInput;
    let failed = limit_error.is_some()
        || matches!(run.status, Status::Failed | Status::Cancelled | Status::Exhausted | Status::RecoveryRequired);
    let outcome = match (limit_error, awaiting_input, run.status) {
        (Some((outcome, _)), _, _) => outcome,
        (None, true, _) => "awaiting_user_input",
        (None, false, Status::Failed) => "failed",
        (None, false, Status::Cancelled) => "cancelled",
        (None, false, Status::Exhausted) => "exhausted",
        (None, false, Status::RecoveryRequired) => "recovery_required",
        (None, false, Status::Running) => "running",
        (None, _, _) => "completed",
    };
    let started_ms = i64::try_from(run.started_at_ms).unwrap_or(i64::MAX);
    let started_at = crate::shared::time::timestamp_from_millis(started_ms);
    let finished_at = crate::shared::time::timestamp_from_millis(
        run.finished_at_ms.map_or(started_ms, |value| i64::try_from(value).unwrap_or(i64::MAX)),
    );
    let conversation_code = (run.session_id != run.id.to_string()).then(|| run.session_id.clone());
    let (input_tokens, output_tokens) = match result {
        Some(result) => (tokens(result.usage.input_tokens), tokens(result.usage.output_tokens)),
        None => (None, None),
    };
    AgentRunHistoryRecord {
        id: display_id(run.id),
        run_code: run.id.to_string(),
        conversation_code,
        workspace_code: scope.workspace_code.clone(),
        user_code: scope.user_code.clone(),
        task_code: scope.task_code.clone(),
        model_code: model_code.unwrap_or_default(),
        reasoning_effort: None,
        status: if failed { AgentRunStatus::Failed } else { AgentRunStatus::Completed },
        outcome: outcome.into(),
        step_count: result.map_or(0, |result| u32::try_from(result.steps).unwrap_or(u32::MAX)),
        observation_count: result.map_or(0, |result| u32::try_from(result.tool_calls).unwrap_or(u32::MAX)),
        input_tokens,
        output_tokens,
        total_tokens: input_tokens.zip(output_tokens).map(|(input, output)| input.saturating_add(output)),
        output_preview: result.map(|result| format!("output_chars:{}", result.output.chars().count())),
        error_code: limit_error.map(|(_, code)| code.into()),
        error_message: limit_error
            .map(|_| "agent run exceeded a configured limit".into())
            .or_else(|| run.error.as_deref().map(|error| format!("diagnostic_chars:{}", error.chars().count()))),
        started_at,
        created_at: finished_at.clone(),
        finished_at,
    }
}

impl AgentRunHistoryRepository for SqliteAgentRunRepository {
    fn list_runs(&mut self) -> Result<Vec<AgentRunHistoryRecord>, AgentRunHistoryError> {
        blocking(async { self.project(None, None).await })
    }
    fn get_run(&mut self, code: &str) -> Result<AgentRunHistoryRecord, AgentRunHistoryError> {
        blocking(async {
            let id = fw::RunId::parse_str(code).map_err(|_| AgentRunHistoryError::RunNotFound)?;
            let framework = self
                .host
                .storage_framework()
                .await
                .map_err(|_| AgentRunHistoryError::StorageFailure)?;
            let run = framework
                .runs()
                .map_err(|_| AgentRunHistoryError::StorageFailure)?
                .get(id)
                .await
                .map_err(|_| AgentRunHistoryError::RunNotFound)?;
            let scope = self
                .scopes(Some(&run.session_id))
                .await?
                .into_iter()
                .next()
                .ok_or(AgentRunHistoryError::RunNotFound)?;
            // Metadata of the last step only, not the run's whole transcript.
            let model_code = framework
                .history()
                .map_err(|_| AgentRunHistoryError::StorageFailure)?
                .latest_step_models(&[run.id])
                .await
                .ok()
                .and_then(|models| models.into_iter().next().flatten())
                .map(|model| model.model);
            Ok(record(&scope, run, model_code))
        })
    }
    fn next_id(&mut self) -> Result<i64, AgentRunHistoryError> {
        use crate::shared::id::SnowflakeIdProvider;
        crate::shared::id::SnowflakedSnowflakeIdProvider::default()
            .next_id()
            .map(|id| id.value())
            .map_err(|_| AgentRunHistoryError::StorageFailure)
    }
    /// Framework run records are the source of truth; there is nothing to journal.
    fn create_run(&mut self, _record: &AgentRunHistoryRecord) -> Result<(), AgentRunHistoryError> {
        Ok(())
    }
}
