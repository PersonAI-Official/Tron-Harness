use crate::domain::chat::{
    SaveSessionPlanInput, SessionArtifactEntry, SessionPlanDocument, SessionPlanMetadata,
};

impl ChatService {
    /// Read the persisted plan metadata and Markdown body for one session.
    pub fn get_session_plan(
        &self,
        session_code: &str,
    ) -> Result<Option<SessionPlanDocument>, ChatError> {
        let host = self.framework_host().ok_or(ChatError::StorageFailure)?;
        let mut repository = self.repository();
        let session = repository.get_session(session_code)?;
        super::plan_store::load_plan_with_repository(host, &mut **repository, &session)
    }

    /// Validate, write and upsert the session's plan. Re-saving replaces the
    /// body and increments its revision while returning the status to DRAFT.
    pub fn save_session_plan(
        &self,
        session_code: &str,
        input: SaveSessionPlanInput,
    ) -> Result<SessionPlanMetadata, ChatError> {
        let host = self.framework_host().ok_or(ChatError::StorageFailure)?;
        let mut repository = self.repository();
        let session = repository.get_session(session_code)?;
        super::plan_store::save_plan_with_repository(host, &mut **repository, &session, input)
    }

    /// Approve the exact plan revision and leave plan mode in one transaction.
    pub fn approve_session_plan(
        &self,
        session_code: &str,
        expected_revision: Option<i64>,
    ) -> Result<(SessionPlanMetadata, ChatSession), ChatError> {
        let now_ms = chrono::Utc::now().timestamp_millis();
        let (plan, session) = {
            let mut repository = self.repository();
            repository.approve_session_plan_and_leave_plan_mode(
                session_code,
                expected_revision,
                now_ms,
            )?
        };
        if let Err(error) = self
            .active_runs
            .update_execution_mode(session_code, session.execution_mode)
        {
            tracing::warn!(
                %error,
                session_code,
                "could not sync approved plan execution mode to the active run"
            );
        }
        Ok((plan, session))
    }

    /// Public artifact list of one session ordered newest run first. Disk paths
    /// are never part of the returned projection.
    pub fn list_session_artifacts(
        &self,
        session_code: &str,
    ) -> Result<Vec<SessionArtifactEntry>, ChatError> {
        let mut repository = self.repository();
        super::plan_store::list_artifacts_with_repository(&mut **repository, session_code)
    }
}
