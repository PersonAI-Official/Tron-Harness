mod admission;
mod archives;
pub use archives::ArchiveError;
mod attachments;
pub(crate) mod composer_input;
mod dto;
mod goal_loop;
pub(crate) mod history_error;
pub(crate) mod model_resolution;
mod plan_store;
pub(crate) use plan_store::{load_session_plan_for_host, save_session_plan_for_host};
mod port;
mod run_control;
mod service;
mod steer;
pub(crate) mod subagent_error;
mod title;

pub use dto::{
    ChatResumeEntry, ChatSendResult, ChatSessionAttachmentUploadCommand, ChatSessionQuery,
    ChatSteerResult, CreateChatSessionCommand, SendChatMessageCommand, SessionWorkspace,
    SteerChatMessageCommand, UpdateChatSessionCommand,
};
pub use port::{
    ChatContainer, ChatContainerSnapshot, ChatRepository, ChatSessionTitle, ContainerMutation,
    CreateSessionFuture, PendingInteractionCounts,
};
pub use run_control::{
    ActiveChatRunSnapshot, ChatActiveRunState, ChatRunControlError, GetActiveChatRunResult,
    StopChatRunCommand, StopChatRunResult,
};
pub use service::management::{
    ChatSessionBatchItem, ChatSessionBatchResult, ChatSessionManagementQuery,
    ChatSessionManagementSourceFilter, ChatSessionMoveCommand, ChatSessionStopError,
    ManagedChatSession,
};
pub(crate) use service::SendStreamParams;
pub use service::{
    ArtifactContent, ChatSendError, ChatService, ChatSessionChange, ChatSessionChangeKind,
    SendMessageContext,
};
pub use steer::ChatSteerError;

pub(crate) mod a2ui_error;
