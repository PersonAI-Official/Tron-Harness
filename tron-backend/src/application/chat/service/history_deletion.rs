use super::ChatService;
use crate::application::agent::FrameworkHost;
use eliteforge_agent_core as fw;

impl ChatService {
    pub async fn delete_history_turn(
        &self,
        host: &FrameworkHost,
        session: &str,
        root: fw::RunId,
        version: &str,
    ) -> Result<String, fw::StateError> {
        let run = fw::RunId::new_v4().to_string();
        let reservation = self
            .active_runs
            .reserve(session, &run, "HISTORY_EDIT", false)
            .map_err(|_| fw::StateError::Busy)?;
        let revision = host.delete_history_turn(session, root, version).await?;
        drop(reservation);
        self.notify_session_event_by_code(
            session,
            super::ChatSessionChangeKind::HistoryChanged,
            Some(root.to_string()),
        );
        Ok(revision)
    }
}
