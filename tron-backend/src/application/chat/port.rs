use crate::domain::chat::{
    ChatError, ChatMessage, ChatSession, ChatUserInputRequest, SessionPlanMetadata,
};
use std::future::Future;
use std::pin::Pin;

/// A session creation that runs on the caller's task, so it can join an
/// ambient `SharedDatabase` transaction (a blocking helper would deadlock).
pub type CreateSessionFuture =
    Pin<Box<dyn Future<Output = Result<(), ChatError>> + Send>>;

pub struct ChatSessionTitle {
    pub session_code: String,
    pub workspace_code: String,
    pub title: String,
}

/// A sidebar container; directory scope includes registered descendants.
#[derive(Clone, Debug)]
pub enum ChatContainer {
    Project {
        workspace_code: String,
        project_code: String,
    },
    Directory {
        workspace_code: String,
        directory_code: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContainerMutation {
    ArchiveSessions,
    ArchiveContainer,
    DeleteContainer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatContainerSnapshot {
    pub directory_codes: Vec<String>,
    pub session_codes: Vec<String>,
    pub attachment_codes: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PendingInteractionCounts {
    pub input: u32,
    pub approval: u32,
    pub draft_plan: bool,
}

pub trait ChatRepository: Send {
    fn validate_annotation_sources(
        &mut self,
        session: &str,
        annotations: &[eliteforge_agent_core::MessageAnnotation],
    ) -> Result<(), ChatError>;
    fn session_titles(&mut self, codes: &[String]) -> Result<Vec<ChatSessionTitle>, ChatError>;
    fn sessions_by_codes(&mut self, codes: &[String]) -> Result<Vec<ChatSession>, ChatError>;
    fn pending_interaction_counts(
        &mut self,
        codes: &[String],
    ) -> Result<std::collections::BTreeMap<String, PendingInteractionCounts>, ChatError>;
    fn create_session(&mut self, session: &ChatSession) -> Result<(), ChatError>;
    /// `create_session` as a future for callers that already hold the storage
    /// transaction. Implementations must not block internally.
    fn create_session_future(&mut self, _session: ChatSession) -> CreateSessionFuture {
        Box::pin(async { Err(ChatError::StorageFailure) })
    }
    fn delete_session(&mut self, session_code: &str) -> Result<(), ChatError>;
    fn delete_expired_heartbeat_session(&mut self, session_code: &str) -> Result<(), ChatError> {
        self.delete_session(session_code)
    }
    /// Cancel persisted waiting/lingering runs, pending interactions,
    /// checkpoints, active goals and branch leases for sessions whose
    /// in-memory runs have already been stopped.
    fn cancel_inactive_session_runs(
        &mut self,
        _session_codes: &[String],
    ) -> Result<usize, ChatError> {
        Ok(0)
    }
    fn list_sessions(&mut self) -> Result<Vec<ChatSession>, ChatError> {
        self.list_sessions_scoped(None, None)
    }
    fn list_sessions_scoped(
        &mut self,
        workspace: Option<&str>,
        source: Option<crate::domain::chat::ChatSessionSourceType>,
    ) -> Result<Vec<ChatSession>, ChatError>;
    fn session_codes_by_workspaces(
        &mut self,
        workspace_codes: &[String],
    ) -> Result<Vec<String>, ChatError>;
    fn list_managed_sessions(
        &mut self,
        workspace_code: Option<&str>,
        status: Option<crate::domain::chat::ChatSessionStatus>,
        source_type: Option<crate::application::chat::ChatSessionManagementSourceFilter>,
        search: Option<&str>,
        offset: u32,
        limit: u32,
    ) -> Result<(Vec<ChatSession>, u64), ChatError>;
    fn find_source_session(
        &mut self,
        user: &str,
        source: &str,
    ) -> Result<Option<ChatSession>, ChatError>;
    fn get_session(&mut self, session_code: &str) -> Result<ChatSession, ChatError>;
    fn update_session_status(
        &mut self,
        session_code: &str,
        status: crate::domain::chat::ChatSessionStatus,
        updated_at: &str,
    ) -> Result<(), ChatError>;
    fn update_session_title(
        &mut self,
        session_code: &str,
        title: &str,
        updated_at: &str,
    ) -> Result<(), ChatError> {
        self.update_session_settings(session_code, Some(title), None, None, updated_at)
    }
    fn update_session_settings(
        &mut self,
        session_code: &str,
        title: Option<&str>,
        execution_mode: Option<crate::domain::agent::ToolExecutionMode>,
        plan_mode: Option<bool>,
        updated_at: &str,
    ) -> Result<(), ChatError>;
    /// Atomically change placement and execution directory.
    fn update_session_location(
        &mut self,
        session_code: &str,
        project_code: Option<&str>,
        directory_code: Option<&str>,
        working_directory_code: Option<&str>,
    ) -> Result<(), ChatError>;
    fn reorder_sessions(
        &mut self,
        workspace_code: &str,
        session_codes: &[String],
    ) -> Result<(), ChatError>;
    fn container_snapshot(
        &mut self,
        container: &ChatContainer,
    ) -> Result<ChatContainerSnapshot, ChatError>;
    /// Recheck the snapshot in the write transaction before changing any rows.
    fn mutate_container(
        &mut self,
        container: &ChatContainer,
        expected: &ChatContainerSnapshot,
        mutation: ContainerMutation,
    ) -> Result<(), ChatError>;
    /// Move a session to a (possibly different) workspace and topic. The
    /// working directory must already belong to the target workspace.
    fn update_managed_session_location(
        &mut self,
        session_code: &str,
        target_workspace_code: &str,
        project_code: Option<&str>,
        working_directory_code: Option<&str>,
    ) -> Result<(), ChatError>;
    fn update_session_run(
        &mut self,
        session_code: &str,
        run_code: &str,
        run_status: &str,
        agent_code: Option<&str>,
        system_agent_session_id: Option<&str>,
        updated_at: &str,
    ) -> Result<(), ChatError>;
    fn runtime_session_id(
        &mut self,
        conversation_code: &str,
        runtime_adapter_key: &str,
        agent_code: &str,
    ) -> Result<Option<String>, ChatError>;
    fn upsert_runtime_session(
        &mut self,
        conversation_code: &str,
        runtime_adapter_key: &str,
        agent_code: &str,
        runtime_session_id: &str,
        last_run_code: Option<&str>,
        updated_at: &str,
    ) -> Result<(), ChatError>;
    fn create_message(&mut self, message: &ChatMessage) -> Result<(), ChatError>;
    /// Persist private delivery records for one finished run. These records
    /// never enter the public message DTO.
    fn append_artifacts(
        &mut self,
        session_code: &str,
        run_code: &str,
        message_code: &str,
        records: &[crate::domain::chat::ArtifactRecord],
    ) -> Result<(), ChatError>;
    /// Private delivery records of a session keyed by run code.
    fn artifacts_by_session(
        &mut self,
        session_code: &str,
    ) -> Result<
        std::collections::BTreeMap<String, Vec<crate::domain::chat::ArtifactRecord>>,
        ChatError,
    >;
    /// Persisted plan metadata of one session, absent until `save_plan` runs.
    fn get_session_plan(
        &mut self,
        session_code: &str,
    ) -> Result<Option<SessionPlanMetadata>, ChatError>;
    /// Insert the first plan revision or replace the current draft. Existing
    /// records keep their identity, creation time and approval receipt while
    /// `revision` is incremented and the status returns to `DRAFT`.
    fn upsert_session_plan(
        &mut self,
        metadata: &SessionPlanMetadata,
    ) -> Result<SessionPlanMetadata, ChatError>;
    /// Atomically approve the current plan revision and leave plan mode. The
    /// session's execution mode is preserved.
    fn approve_session_plan_and_leave_plan_mode(
        &mut self,
        session_code: &str,
        expected_revision: Option<i64>,
        now_ms: i64,
    ) -> Result<(SessionPlanMetadata, ChatSession), ChatError>;
    /// Copy one persisted plan record (status, revision and approval receipt
    /// included) to a branched session under a new plan identity.
    fn copy_session_plan_record(
        &mut self,
        source_session_code: &str,
        target_session_code: &str,
        plan_id: &str,
    ) -> Result<Option<SessionPlanMetadata>, ChatError>;
    fn list_messages(&mut self, session_code: &str) -> Result<Vec<ChatMessage>, ChatError>;
    fn list_user_input_requests(
        &mut self,
        session_code: &str,
    ) -> Result<Vec<ChatUserInputRequest>, ChatError>;
    fn create_user_input_request(
        &mut self,
        request: &ChatUserInputRequest,
    ) -> Result<(), ChatError>;
}
