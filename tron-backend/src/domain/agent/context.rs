use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

use super::{AgentKind, AgentMessage, AgentModelConfig, ToolObservation};

/// Maximum number of sessions an offloaded output read may be authorized for.
const MAX_AUTHORIZED_ARTIFACT_SESSIONS: usize = 8;

/// Bytes and display name of a framework `offloaded_output` artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffloadedArtifact {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

/// A bounded range of one `offloaded_output` artifact plus the whole size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffloadedArtifactRange {
    pub file_name: String,
    pub size_bytes: u64,
    pub offset: u64,
    pub bytes: Vec<u8>,
}

/// Run-scoped dynamic Skill providers (for example SEP-2640 skills served by
/// an MCP connection) carried from run preparation to the Framework run
/// request. Never serialized or persisted: the providers only live for the
/// logical run that materialized them.
#[derive(Clone)]
pub struct RunSkillAttachments {
    pub providers: eliteforge_agent_core::RunSkillProviders,
    pub skill_names: Vec<String>,
}

impl std::fmt::Debug for RunSkillAttachments {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RunSkillAttachments")
            .field("providers", &self.providers.providers.len())
            .field("skill_names", &self.skill_names)
            .finish()
    }
}

impl PartialEq for RunSkillAttachments {
    fn eq(&self, other: &Self) -> bool {
        self.skill_names == other.skill_names
            && self.providers.providers.len() == other.providers.providers.len()
            && self
                .providers
                .providers
                .iter()
                .zip(&other.providers.providers)
                .all(|((left_id, left), (right_id, right))| {
                    left_id == right_id && Arc::ptr_eq(left, right)
                })
    }
}

/// Structured failure modes for reading an offloaded output artifact. Callers
/// map these to localized messages; the reader never trusts model-supplied
/// session identifiers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OffloadedArtifactError {
    InvalidId,
    NotFound,
    TooLarge { limit: u64 },
    Unavailable,
    ReadFailed(String),
}

/// Trusted, run-scoped reader for framework `offloaded_output` artifacts.
///
/// Implementations are supplied by the native harness from the run's framework
/// services and enforce session ownership on every read.
pub trait OffloadedArtifactReader: Send + Sync {
    fn read(&self, artifact_id: &str) -> Result<OffloadedArtifact, OffloadedArtifactError>;

    /// Read `[offset, offset + max_bytes)` and report the whole artifact size.
    fn read_range(
        &self,
        artifact_id: &str,
        offset: u64,
        max_bytes: usize,
    ) -> Result<OffloadedArtifactRange, OffloadedArtifactError> {
        let artifact = self.read(artifact_id)?;
        let size_bytes = artifact.bytes.len() as u64;
        let start = offset.min(size_bytes);
        let end = start.saturating_add(max_bytes as u64).min(size_bytes);
        Ok(OffloadedArtifactRange {
            file_name: artifact.file_name,
            size_bytes,
            offset: start,
            bytes: artifact.bytes[start as usize..end as usize].to_vec(),
        })
    }
}

/// Cheap handle stored on [`AgentRunContext`] without exposing the reader type.
/// It is pointer-identity comparable and never serialized.
#[derive(Clone)]
pub struct RuntimeArtifactAccess(Arc<dyn OffloadedArtifactReader>);

impl RuntimeArtifactAccess {
    pub fn new(reader: Arc<dyn OffloadedArtifactReader>) -> Self {
        Self(reader)
    }

    pub fn read(&self, artifact_id: &str) -> Result<OffloadedArtifact, OffloadedArtifactError> {
        self.0.read(artifact_id)
    }

    pub fn read_range(
        &self,
        artifact_id: &str,
        offset: u64,
        max_bytes: usize,
    ) -> Result<OffloadedArtifactRange, OffloadedArtifactError> {
        self.0.read_range(artifact_id, offset, max_bytes)
    }
}

impl std::fmt::Debug for RuntimeArtifactAccess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RuntimeArtifactAccess")
    }
}

impl PartialEq for RuntimeArtifactAccess {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ToolExecutionMode {
    #[default]
    Controlled,
    AutoApprove,
    /// Read-only research run: the Agent inspects the workspace and presents a
    /// plan. State-changing tools are denied until the user leaves this mode.
    Plan,
}

impl ToolExecutionMode {
    /// Legacy sessions encoded the read-only flag in the approval policy.
    pub fn split_plan(self, plan: bool) -> (Self, bool) {
        match self {
            Self::Plan => (Self::Controlled, true),
            policy => (policy, plan),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveVariable {
    pub key: String,
    pub value: String,
    pub source: String,
    #[serde(default)]
    pub sensitive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveSkill {
    pub skill_name: String,
    pub description: String,
    pub instruction: Option<String>,
    pub tool_names: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveTool {
    pub tool_name: String,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain_code: Option<String>,
    pub description: String,
    pub input_schema: Value,
    pub skill_name: Option<String>,
    pub required_variable_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentExecutionScope {
    /// Validated execution workspace; independent of platform session ownership.
    #[serde(default)]
    pub workspace_code: Option<String>,
    #[serde(default)]
    pub workspace_name: Option<String>,
    #[serde(default)]
    pub page_context: Option<AgentPageContext>,
    #[serde(default)]
    pub project_code: Option<String>,
    #[serde(default)]
    pub directory_code: Option<String>,
    pub local_directory: Option<String>,
    pub branch_name: Option<String>,
    pub task_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub allowed_local_directories: Vec<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPageContext {
    pub title: Option<String>,
    pub path: Option<String>,
    pub tab_title: Option<String>,
    pub workspace_code: Option<String>,
    pub workspace_name: Option<String>,
    pub target: Option<AgentPageTarget>,
    /// Capability pack page origin (`/capability-pages/:packId/:surfaceId`).
    #[serde(default)]
    pub pack_id: Option<String>,
    #[serde(default)]
    pub surface_id: Option<String>,
    /// Short plugin-provided summary of the current UI state for the Agent.
    #[serde(default)]
    pub summary: Option<String>,
    /// Plugin-provided structured state attached to the current page snapshot.
    #[serde(default)]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPageTarget {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentShortTermMemoryRunContext {
    pub session_code: String,
    pub input_code: String,
    pub input_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_metadata: Option<Value>,
    pub prompt_prefix: Vec<AgentMessage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prompt_prefix_sources: Vec<Option<AgentPromptPrefixSource>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_input_message: Option<AgentMessage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_code: Option<String>,
    #[serde(default)]
    pub todo_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPromptPrefixSource {
    pub catalog_key: String,
    pub prompt_code: String,
    pub locale: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoModelRouteContext {
    #[serde(default)]
    pub candidate_model_codes: Vec<String>,
    /// In-memory initial authorization snapshot; never persist credentials.
    /// Resumed runs without a snapshot must re-read authorization.
    #[serde(skip)]
    pub authorized_candidates: Vec<AutoModelCandidate>,
    #[serde(skip)]
    pub authorization_scope: Option<String>,
    pub session_code: String,
    pub agent_code: String,
    pub current_candidate_key: String,
    #[serde(default)]
    pub failed_candidate_keys: Vec<String>,
    #[serde(default)]
    pub fallback_attempts: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRunLimits {
    /// Zero means unlimited model steps for this run.
    pub max_steps: u32,
    /// Zero means unlimited tool invocations for this run.
    pub max_tool_calls: u32,
    #[serde(default = "default_max_parallel_tool_calls")]
    pub max_parallel_tool_calls: u32,
}

impl Default for AgentRunLimits {
    fn default() -> Self {
        Self {
            max_steps: 0,
            max_tool_calls: 0,
            max_parallel_tool_calls: default_max_parallel_tool_calls(),
        }
    }
}

fn default_max_parallel_tool_calls() -> u32 {
    10
}

/// Trusted ownership supplied by the host; never accepted from tool arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCollaborationOwner {
    pub kind: String,
    pub code: String,
    pub origin_session_code: Option<String>,
    pub task_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRunContext {
    /// Selected by the user on the owning session, never by tool arguments.
    #[serde(default)]
    pub tool_execution_mode: ToolExecutionMode,
    #[serde(default)]
    pub collaboration_owner: Option<AgentCollaborationOwner>,
    /// Server-resolved identity; older saved runs omit it and receive no KB context.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_code: Option<String>,
    pub conversation_code: Option<String>,
    pub run_code: String,
    pub workspace_code: String,
    pub user_code: Option<String>,
    pub locale: String,
    pub time_zone: String,
    pub request_id: Option<String>,
    pub stream_key: Option<String>,
    pub agent_kind: AgentKind,
    pub system_agent_session_id: Option<String>,
    #[serde(default)]
    pub system_agent_fast_mode: bool,
    pub model: AgentModelConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_model_route: Option<AutoModelRouteContext>,
    pub variables: Vec<EffectiveVariable>,
    pub skills: Vec<EffectiveSkill>,
    /// Tool schemas currently exposed to the model.
    pub tools: Vec<EffectiveTool>,
    /// Complete tool set authorized by the resolved agent policy.
    ///
    /// Older manually-constructed contexts may omit this field. In that case
    /// `authorized_tools` falls back to the exposed tool set.
    #[serde(default)]
    pub effective_tools: Vec<EffectiveTool>,
    /// Server-resolved selection rule and optional request narrowing for this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_assignment: Option<AgentToolAssignment>,
    #[serde(default)]
    pub execution_scope: AgentExecutionScope,
    /// Per-invocation, permission-filtered topic data for external CLI agents.
    /// Recomputed for the caller and never persisted as part of a saved run.
    #[serde(skip)]
    pub external_topic_snapshot: Option<String>,
    /// Trusted run-scoped reader for framework `offloaded_output` artifacts.
    /// Populated by the native harness from run services; never serialized and
    /// never derived from model-supplied session identifiers.
    #[serde(skip)]
    pub runtime_artifacts: Option<RuntimeArtifactAccess>,
    /// Run-scoped dynamic skill providers contributed by MCP servers for this
    /// logical run (never serialized; re-materialized on every run prepare).
    #[serde(skip)]
    pub run_skill_attachments: Option<RunSkillAttachments>,
    /// Host-only override for the user-turn message sender provenance (for example
    /// when a PersonAI initiates or resumes a workspace task or recovers a session).
    #[serde(skip)]
    pub message_sender_override: Option<eliteforge_agent_core::MessageSender>,
    pub limits: AgentRunLimits,
    /// Shared transcript snapshot. Clones across preparation, turn state and
    /// the model call are pointer copies instead of O(history) deep copies;
    /// mutations go through `Arc::make_mut` (copy-on-write only when shared).
    pub messages: std::sync::Arc<Vec<AgentMessage>>,
    pub observations: Vec<ToolObservation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short_term_memory: Option<AgentShortTermMemoryRunContext>,
    pub started_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentToolAssignment {
    pub mode: super::ToolAssignmentMode,
    #[serde(default)]
    pub selected_category_codes: Vec<String>,
    pub selected_tool_codes: Vec<String>,
    /// Empty means no additional request restriction, never an empty grant.
    pub requested_tool_names: Vec<String>,
}

impl AgentToolAssignment {
    pub fn selects(&self, tool: &super::ToolCatalogRecord) -> bool {
        self.mode.selects_policy(
            tool,
            &self.selected_tool_codes,
            &self.selected_category_codes,
        ) && (self.requested_tool_names.is_empty()
            || self.requested_tool_names.contains(&tool.tool_name))
    }
}

impl AgentRunContext {
    pub(crate) fn execution_workspace_code(&self) -> &str {
        self.execution_scope
            .workspace_code
            .as_deref()
            .unwrap_or(&self.workspace_code)
    }

    pub(crate) fn is_owning_assistant(&self) -> bool {
        self.collaboration_owner.as_ref().is_some_and(|owner| {
            owner.kind == "ASSISTANT"
                && self.agent_code.as_deref() == Some(owner.code.as_str())
                && owner.origin_session_code.is_some()
                && self.conversation_code == owner.origin_session_code
        })
    }

    pub(crate) fn is_platform_assistant(&self) -> bool {
        self.workspace_code.trim().is_empty()
            && self
                .collaboration_owner
                .as_ref()
                .is_some_and(|owner| owner.kind == "ASSISTANT" && !owner.code.trim().is_empty())
    }

    /// Sessions whose framework artifacts this run may read: its own session
    /// and a server-bound delegation origin. Never derived from tool input.
    pub(crate) fn authorized_artifact_sessions(&self) -> Vec<String> {
        let mut sessions = Vec::new();
        if let Some(current) = self
            .conversation_code
            .as_deref()
            .map(str::trim)
            .filter(|session| !session.is_empty())
        {
            sessions.push(current.to_owned());
        }
        if let Some(owner) = self.collaboration_owner.as_ref() {
            let trusted_owner = (owner.kind == "USER"
                && owner.code == self.user_code.as_deref().unwrap_or("system"))
                || owner.kind == "ASSISTANT";
            if trusted_owner
                && let Some(origin) = owner
                    .origin_session_code
                    .as_deref()
                    .map(str::trim)
                    .filter(|origin| !origin.is_empty())
                && !sessions.iter().any(|session| session == origin)
            {
                sessions.push(origin.to_owned());
            }
        }
        sessions.truncate(MAX_AUTHORIZED_ARTIFACT_SESSIONS);
        sessions
    }

    pub(crate) fn uses_platform_agent_definition(&self) -> bool {
        self.workspace_code.is_empty()
            || self.collaboration_owner.as_ref().is_some_and(|owner| {
                owner.kind.eq_ignore_ascii_case("ASSISTANT")
                    && self.agent_code.as_deref() == Some(owner.code.as_str())
            })
    }

    pub(crate) fn memory_scope(
        &self,
        session: &str,
    ) -> Result<eliteforge_agent_official_plugin_memory::MemoryScope, eliteforge_agent_core::MemoryError> {
        if self.workspace_code.is_empty() {
            eliteforge_agent_official_plugin_memory::MemoryScope::platform(session)
        } else {
            eliteforge_agent_official_plugin_memory::MemoryScope::new(&self.workspace_code, session)
        }
    }

    pub fn authorized_tools(&self) -> &[EffectiveTool] {
        if self.effective_tools.is_empty() {
            &self.tools
        } else {
            &self.effective_tools
        }
    }

    pub fn is_tool_authorized(&self, tool_name: &str) -> bool {
        if !crate::domain::computer_use::allows(self.agent_code.as_deref().unwrap_or(""))
            && crate::domain::computer_use::is_tool("", tool_name, None, None)
        {
            return false;
        }
        self.authorized_tools()
            .iter()
            .any(|tool| tool.tool_name == tool_name)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AutoModelCandidate {
    pub selection: crate::domain::model_provider::ModelSelection,
    pub config: super::AgentModelConfig,
}
