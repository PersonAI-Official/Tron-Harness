mod messages;
pub(crate) use messages::decode as decode_native_message;
mod model;
pub(crate) use model::NativeModelScope;
mod presentation;
pub(crate) use presentation::consume_native_agui_group;

mod context;
mod context_auxiliary;
mod context_projection;
mod context_providers;
mod http_variables;
pub(crate) mod token_estimation;

#[derive(Debug, Clone)]
pub(crate) struct ContextLayoutContributorInfo {
    pub provider_id: String,
    pub block_id: String,
    pub metadata: eliteforge_agent_core::ContextBlockMetadata,
    pub kind: eliteforge_agent_core::ContextSourceKind,
}

mod assistant_context;

pub(crate) mod goal_autonomy;
mod tools;
pub(crate) use tools::ToolFinished;

mod capability_catalog;
mod host;

/// Runtime initialization failures must not be reported as invalid user answers.
#[derive(Debug)]
pub(crate) enum NativeResumeError {
    Runtime(crate::domain::agent::AgentError),
    Response(crate::domain::agent::AgentError),
}

impl From<crate::domain::agent::AgentError> for NativeResumeError {
    fn from(error: crate::domain::agent::AgentError) -> Self {
        Self::Response(error)
    }
}

mod host_remote_access;
pub use capability_catalog::{
    CapabilityPackInfo, ExtensionImplementationInfo, ExtensionImplementationStatus,
    ExtensionSelectionMode, builtin_pack_categories, capability_pack_catalog,
    capability_pack_catalog_with_state, capability_pack_installed,
    extension_implementation_catalog, extension_implementation_catalog_with_state,
    install_capability_pack, installed_capability_packs, installed_extension_implementations,
    is_builtin_capability_pack, query_installed_capability_packs, read_installed_pack_readme,
};
pub(crate) use host::host_agents::CapabilityPackAgentInfo;
pub(crate) use host::host_surfaces::{
    CapabilitySurface, CapabilitySurfacesManifest, SurfaceAsset, SurfaceIframeBundle,
    SurfacePackEntry, SurfaceToolError,
};
pub use host::host_surfaces::{ValidatedCapabilityPack, validate_capability_pack_dir};
pub use host::{
    AssistantThreadCatalogItem, AssistantThreadRecoveryRequest, CapabilityQueueEnqueueError,
    CapabilityQueueSnapshot,
    FrameworkHost, LocalImportEnqueueError, LocalImportEnqueued, PackLifecycle, SubagentRecord,
    SubagentView, ThreadFeedback, ThreadFeedbackSink,
};
pub(crate) use host::{
    ImplementationToggleError, PackConfigurationError, PackConfigurationSnapshot, PendingSudoInput,
    SudoInputError,
};

mod external;
mod external_handoff;
mod native_session_scope;
mod native_sessions;
pub(crate) use external::FrameworkExternalRuntime;
pub(crate) use native_session_scope::NativeCollaborationScope;

mod question;

mod auxiliary_models;
pub(crate) use auxiliary_models::attach_auxiliary_model;
pub(crate) use auxiliary_models::attach_external_goal_model;

pub(crate) mod summary_loop;

mod command_risk_review;

/// Product policies use zero for unlimited; the SDK reserves zero for no tool access.
fn runtime_count_limit(value: u32) -> usize {
    if value == 0 {
        eliteforge_agent_framework::RunLimits::UNLIMITED_COUNT
    } else {
        value as usize
    }
}
