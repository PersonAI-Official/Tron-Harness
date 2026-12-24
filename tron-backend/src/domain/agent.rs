mod text_patch;
pub use text_patch::{FilePatch, apply_text_hunks, parse_text_patch};
mod agui;
mod application_context;
mod collaboration;
mod context;
mod error;
mod history;
mod kind;
mod management;
mod message;
mod model_config;
mod model_exchange;
mod run;
mod tool;
pub(crate) use tool::validate_workspace_request;
mod tool_assignment;
pub use tool_assignment::ToolAssignmentStrategy;
mod token_estimation;
mod tool_schema;

pub use agui::{
    AgentAguiEvent, AgentAguiEventSnapshot, AgentAguiProtocolEvent, AgentAguiStreamState,
};
pub use application_context::{
    ApplicationDirectoryContext, ApplicationDirectoryStatus, GitWorktreeContext,
};
pub use collaboration::{
    AgentAssignment, AgentExecutionMode, AgentRunPlanStep, CollaborationArtifact,
    CollaborationDecision, CollaborationRun, CollaborationRunStatus, CollaborationStep,
    CollaborationStepExecutionMode, CollaborationStepStatus, HandoffContext,
};
pub use context::{
    AgentCollaborationOwner, AgentExecutionScope, AgentPageContext, AgentPageTarget,
    AgentPromptPrefixSource, AgentRunContext, AgentRunLimits, AgentShortTermMemoryRunContext,
    AgentToolAssignment, AutoModelCandidate, AutoModelRouteContext, EffectiveSkill, EffectiveTool,
    EffectiveVariable, OffloadedArtifact, OffloadedArtifactError, OffloadedArtifactRange,
    OffloadedArtifactReader, RunSkillAttachments, RuntimeArtifactAccess, ToolExecutionMode,
};
pub use error::AgentError;
pub use history::{
    AgentRunHistoryError, AgentRunHistoryQuery, AgentRunHistoryRecord, PagedAgentRunHistoryRecords,
};
pub use kind::{AgentKind, AgentModelProtocol, AgentRuntimeKind};
pub use management::{
    AgentManagementError, AgentRuntimeType, InternalAgentPolicySource, InternalAgentToolPolicy,
    ManagedAgentSource, ManagedAgentType, ManagedSystemAgentRecord, McpAccessMode,
    NativeToolConfig, NativeToolScheme, PlatformInternalAgentConfig,
    RuntimeAdapterCapabilityRecord, SystemAgentModelCacheRecord, SystemAgentModelCacheState,
    SystemAgentModelRecord, SystemAgentRegistryEntry, SystemAgentStatus, SystemAgentSyncResult,
    ToolAssignmentMode, ToolAvailabilityState, ToolCatalogIssue, ToolCatalogRecord,
    ToolDomainRecord, ToolOperationKind, WorkspaceInternalAgentDefinition,
    WorkspaceInternalAgentMcpServerAssignment, WorkspaceInternalAgentPolicy,
    WorkspaceInternalAgentToolAssignment, WorkspaceSystemAgentPolicy,
};
pub use message::{AgentMessage, AgentMessagePart};
pub use model_config::{AgentModelConfig, AgentModelIdentity};
pub use model_exchange::{
    ModelFinish, ModelOutputItem, ModelRequest, ModelResponse, ModelStreamEvent,
    ModelStreamEventKind, ModelTokenUsage, TokenEstimateSnapshot, TokenUsageAuditSnapshot,
    ToolCall,
};
pub(crate) use model_exchange::{responses_function_call_item_json, responses_input_item_json};
pub use run::{
    AgentChargedUsage, AgentNativeExecutionSnapshot, AgentNativeInteraction,
    AgentNativeInteractionKind, AgentNativeRunOutcome, AgentNativeRunStatus, AgentRunResult,
    AgentRunStatus,
};
pub use token_estimation::{
    DEFAULT_IMAGE_FALLBACK_TOKENS, ImageTokenModelFamily, MESSAGE_FRAMING_TOKENS,
    MIN_MODEL_IMAGE_DIMENSION_PX, TOOL_CALL_FRAMING_TOKENS, TokenCalibration,
    TokenCalibrationStore, estimate_agent_message_tokens, estimate_base64_image_tokens,
    estimate_image_bytes_tokens, estimate_json_text_tokens, estimate_json_value_tokens,
    estimate_text_tokens, validate_model_image_input,
};
pub use tool::{
    InProcessTool, Tool, ToolError, ToolExecutionControl, ToolExecutionFuture, ToolExecutionResult,
    ToolObservation, ToolObservationMedia, ToolRegistry, ToolRequest,
};
pub use tool_schema::PreparedToolSchema;
