use crate::application::agent::tool_framework::FrameworkToolRegistryExt;
mod tool_access;
use std::{collections::HashMap, sync::Arc};
use tool_access::PreparedToolAccess;

use crate::{
    application::{
        mcp::McpService, prompt::PromptService, short_term_memory::ShortTermMemoryService,
        skill::SkillRegistryService, variable::VariableService, workspace::WorkspaceService,
    },
    domain::{
        agent::{
            AgentExecutionScope, AgentKind, AgentMessage, AgentModelConfig, AgentPageContext,
            AgentPromptPrefixSource, AgentRunContext, AgentRunLimits, AgentRuntimeType,
            AutoModelRouteContext, EffectiveSkill, EffectiveTool, EffectiveVariable, ToolRegistry,
        },
        chat::ChatMessageAttachment,
        prompt::PromptRuntimeProvider,
        workspace::{WorkspaceDetail, WorkspaceStatus},
    },
    shared::{event_bus::EventBusHandle, locale::SupportedLocale},
};

use crate::application::agent::{
    AgentInvocationCommand, AgentInvocationError, AgentManagementService, ResolvedAgentRuntime,
    RuntimeAdapterSelection,
};

use super::{
    agui_warning::McpWarningPublishContext,
    attachments::user_prompt_message,
    build_system_runtime_model_config, generate_agent_run_code,
    helpers::{
        agent_kind_for_runtime, map_agent_error, normalize_optional, required_runtime_command_name,
        runtime_type_label,
    },
    short_term_memory::{ShortTermMemoryActivation, activate_short_term_memory},
};

const MAIN_AGENT_CODE: &str = "main-agent";

fn managed_system_prompt(
    prompt_service: Option<&PromptService>,
    catalog_key: &str,
    runtime_values: &HashMap<PromptRuntimeProvider, serde_json::Value>,
) -> Result<String, AgentInvocationError> {
    if let Some(prompt_service) = prompt_service {
        match prompt_service.runtime_prompt_text(catalog_key, runtime_values) {
            Ok(Some(prompt)) => return Ok(prompt),
            Ok(None) => {}
            Err(error) => {
                return Err(AgentInvocationError::RuntimeFailed(format!(
                    "managed system prompt could not be resolved: {error}"
                )));
            }
        }
    }
    render_builtin_system_prompt(catalog_key, runtime_values)
}

/// Render the bundled body when no managed prompt record is available, so the
/// fallback honours the same runtime-variable contract as the database path
/// instead of leaking `{{placeholder}}` markers into the instructions.
fn render_builtin_system_prompt(
    catalog_key: &str,
    runtime_values: &HashMap<PromptRuntimeProvider, serde_json::Value>,
) -> Result<String, AgentInvocationError> {
    let definition = crate::domain::prompt::builtin_prompt(catalog_key)
        .unwrap_or_else(|| panic!("managed system prompt is missing: {catalog_key}"));
    let body = definition.prompt_body.as_str();
    let variables = crate::domain::prompt::builtin_prompt_variables(catalog_key)
        .unwrap_or_else(|| panic!("managed system prompt is missing: {catalog_key}"));
    // Builtin system prompts declare runtime-provided variables only; a missing
    // value is a contract violation, never a silently blank instruction.
    let mut typed_values = HashMap::with_capacity(variables.len());
    for variable in &variables {
        let provider = variable.runtime_provider.unwrap_or_else(|| {
            panic!(
                "builtin system prompt variables must be runtime-provided: {catalog_key}: {}",
                variable.name
            )
        });
        let value = runtime_values.get(&provider).cloned().ok_or_else(|| {
            AgentInvocationError::RuntimeFailed(format!(
                "runtime variable is unavailable: {catalog_key}: {}",
                variable.name
            ))
        })?;
        typed_values.insert(variable.name.clone(), value);
    }
    crate::domain::prompt::render_typed_template(body, &variables, &typed_values).map_err(|error| {
        AgentInvocationError::RuntimeFailed(format!(
            "managed system prompt could not be rendered: {catalog_key}: {error}"
        ))
    })
}

fn managed_system_prompt_source(catalog_key: &str, locale: &str) -> AgentPromptPrefixSource {
    let definition = crate::domain::prompt::builtin_prompt(catalog_key)
        .unwrap_or_else(|| panic!("managed system prompt is missing: {catalog_key}"));
    AgentPromptPrefixSource {
        catalog_key: definition.catalog_key.clone(),
        prompt_code: definition.prompt_code.clone(),
        locale: locale.to_string(),
    }
}

fn invocation_locale(request_locale: Option<&str>) -> String {
    SupportedLocale::from_raw(request_locale.unwrap_or("zh-CN"))
        .as_str()
        .to_string()
}

/// The catalog records the run actually authorized. The whole workspace catalog
/// is narrowed to the run's authorized tool names so a domain the agent cannot
/// use never reaches the model, and the visible list stays stable for the run.
pub(crate) fn authorized_domain_records(
    management: &AgentManagementService,
    authorized_tools: &[EffectiveTool],
    locale: &str,
) -> Vec<crate::domain::agent::ToolCatalogRecord> {
    let mut records: HashMap<_, _> = management
        .list_tools(None, None, locale)
        .into_iter()
        .map(|record| (record.tool_name.clone(), record))
        .collect();
    authorized_tools
        .iter()
        .filter_map(|tool| {
            let code = tool
                .domain_code
                .as_deref()
                .map(str::trim)
                .filter(|code| !code.is_empty());
            let mut record = records.remove(&tool.tool_name).or_else(|| {
                code.map(|code| crate::domain::agent::ToolCatalogRecord {
                    display: None,
                    tool_code: tool.tool_name.clone(),
                    tool_name: tool.tool_name.clone(),
                    domain_code: code.into(),
                    category: None,
                    source: Default::default(),
                    name: tool.tool_name.clone(),
                    description: tool.description.clone(),
                    operation_kind: crate::domain::agent::ToolOperationKind::Unknown,
                    input_schema: tool.input_schema.clone(),
                    module_owner: "Framework".into(),
                    availability_state: crate::domain::agent::ToolAvailabilityState::Available,
                    sample_result_summary: String::new(),
                })
            })?;
            // Match binding labels: the run's explicit group wins over the catalog.
            if let Some(code) = code {
                record.domain_code = code.into();
            }
            Some(record)
        })
        .collect()
}

/// Authorized inventory is data, kept separate from stable gateway instructions.
pub(crate) fn visible_domain_context(
    domains: &[crate::domain::agent::ToolDomainRecord],
) -> AgentMessage {
    AgentMessage::new(
        "user",
        vec![crate::domain::agent::AgentMessagePart::Context {
            kind: "tool_domains".into(),
            text: serde_json::to_string(domains).expect("domain records serialize"),
            metadata: None,
        }],
    )
}

pub(crate) struct PreparedAgentRun {
    pub leases: crate::application::agent::tool_framework::FrameworkLeaseGuard,
    pub run_code: String,
    pub conversation_code: Option<String>,
    pub workspace_code: String,
    pub user_code: Option<String>,
    pub task_code: Option<String>,
    pub agent_code: String,
    pub objective: String,
    pub model_code: String,
    pub requested_system_agent_session_id: Option<String>,
    pub runtime_selection: RuntimeAdapterSelection,
    pub context: AgentRunContext,
}

#[derive(Clone)]
pub(crate) struct AgentRunContextBuilder {
    fresh_collaboration: bool,
    tool_execution_mode: crate::domain::agent::ToolExecutionMode,
    platform_scope: bool,
    framework_host: Option<crate::application::agent::FrameworkHost>,
    collaboration_owner: Option<crate::domain::agent::AgentCollaborationOwner>,
    assistant_work_context: Option<crate::application::assistant::AssistantService>,
    profiles: Option<crate::application::profile::ProfileRegistryService>,
    time_zone_override: Option<String>,
    workspaces: WorkspaceService,
    variables: VariableService,
    skills: SkillRegistryService,
    management: AgentManagementService,
    mcp: McpService,
    event_bus: EventBusHandle,
    tool_registry: Arc<ToolRegistry>,
    short_term_memory: Option<ShortTermMemoryService>,
    prompt_service: Option<PromptService>,
    navigation: Option<crate::application::navigation::NavigationService>,
    auto_model_route: Option<AutoModelRouteContext>,
    model_router: Option<crate::application::model_router::AgentModelRouter>,
    directory_inspector:
        Option<Arc<dyn crate::application::project::ApplicationDirectoryInspector>>,
}

impl AgentRunContextBuilder {
    pub(crate) fn with_tool_execution_mode(
        mut self,
        mode: crate::domain::agent::ToolExecutionMode,
    ) -> Self {
        self.tool_execution_mode = mode;
        self
    }

    pub(crate) fn with_framework_host(
        mut self,
        host: Option<crate::application::agent::FrameworkHost>,
    ) -> Self {
        self.framework_host = host;
        self
    }

    pub(crate) fn with_assistant_work_context(
        mut self,
        assistants: Option<crate::application::assistant::AssistantService>,
    ) -> Self {
        self.assistant_work_context = assistants;
        self
    }

    pub(crate) fn with_profiles(
        mut self,
        profiles: Option<crate::application::profile::ProfileRegistryService>,
    ) -> Self {
        self.profiles = profiles;
        self
    }

    pub(crate) fn with_time_zone(mut self, time_zone: Option<String>) -> Self {
        self.time_zone_override = time_zone;
        self
    }

    pub(crate) fn assistant_work_context(
        &self,
    ) -> Option<&crate::application::assistant::AssistantService> {
        self.assistant_work_context.as_ref()
    }

    pub(crate) fn with_navigation(
        mut self,
        navigation: Option<crate::application::navigation::NavigationService>,
    ) -> Self {
        self.navigation = navigation;
        self
    }

    pub(crate) fn with_fresh_collaboration(mut self, fresh: bool) -> Self {
        self.fresh_collaboration = fresh;
        self
    }

    pub(crate) fn with_execution_identity(
        mut self,
        platform_scope: bool,
        owner: Option<crate::domain::agent::AgentCollaborationOwner>,
    ) -> Self {
        self.platform_scope = platform_scope;
        self.collaboration_owner = owner;
        self
    }

    pub(crate) fn with_model_router(
        mut self,
        router: crate::application::model_router::AgentModelRouter,
    ) -> Self {
        self.model_router = Some(router);
        self
    }

    pub(crate) fn model_router(
        &self,
    ) -> Option<crate::application::model_router::AgentModelRouter> {
        self.model_router.clone()
    }

    pub(crate) fn directory_inspector(
        &self,
    ) -> Option<Arc<dyn crate::application::project::ApplicationDirectoryInspector>> {
        self.directory_inspector.clone()
    }

    pub(crate) fn agent_management(&self) -> &AgentManagementService {
        &self.management
    }

    // Called by the invocation service and the app bootstrap outside this scope;
    // a parameter struct would require coordinated edits outside the agent scope.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        workspaces: WorkspaceService,
        variables: VariableService,
        skills: SkillRegistryService,
        management: AgentManagementService,
        mcp: McpService,
        event_bus: EventBusHandle,
        tool_registry: Arc<ToolRegistry>,
        short_term_memory: Option<ShortTermMemoryService>,
        prompt_service: Option<PromptService>,
        auto_model_route: Option<AutoModelRouteContext>,
        directory_inspector: Option<
            Arc<dyn crate::application::project::ApplicationDirectoryInspector>,
        >,
    ) -> Self {
        Self {
            platform_scope: false,
            tool_execution_mode: Default::default(),
            framework_host: None,
            fresh_collaboration: false,
            collaboration_owner: None,
            assistant_work_context: None,
            profiles: None,
            time_zone_override: None,
            workspaces,
            variables,
            skills,
            management,
            mcp,
            event_bus,
            tool_registry,
            short_term_memory,
            prompt_service,
            navigation: None,
            auto_model_route,
            model_router: None,
            directory_inspector,
        }
    }

    /// Entry point for run preparation. The returned future is boxed at this
    /// subsystem boundary so every caller (orchestrator, collaboration, goal
    /// attachment) only carries a pointer to the preparation state machine.
    pub(crate) fn prepare(
        &self,
        command: AgentInvocationCommand,
        user_code: Option<String>,
        locale: Option<String>,
    ) -> impl std::future::Future<Output = Result<PreparedAgentRun, AgentInvocationError>> + Send + '_
    {
        Box::pin(self.prepare_inner(command, user_code, locale))
    }

    /// Three-stage preparation keeps the inner future compact:
    /// 1. synchronous validation/resolution (`prepare_sync_inputs`),
    /// 2. MCP tool materialization (the only await whose inputs are the
    ///    already-validated `PreparedSyncInputs`),
    /// 3. synchronous prompt/context assembly (`assemble_prepared_run`),
    ///    followed by the small headless-session adoption probe.
    async fn prepare_inner(
        &self,
        command: AgentInvocationCommand,
        user_code: Option<String>,
        locale: Option<String>,
    ) -> Result<PreparedAgentRun, AgentInvocationError> {
        let mut inputs = self.prepare_sync_inputs(command, user_code, locale)?;
        let variable_values = inputs
            .variables
            .iter()
            .map(|variable| (variable.key.clone(), variable.value.clone()))
            .collect::<HashMap<_, _>>();
        let warning_context = McpWarningPublishContext {
            run_code: &inputs.run_code,
            conversation_code: inputs.requested_conversation_code.as_deref(),
            workspace_code: &inputs.workspace_code,
            user_code: inputs.user_code.as_deref(),
            agent_kind: inputs.agent_kind,
            model: &inputs.model,
            task_code: inputs.requested_task_code.as_deref(),
            interactive: inputs.interactive_mcp_run,
            locale: &inputs.locale,
        };
        // MCP materialization is the one heavy await in preparation; keep its
        // state machine off `prepare`'s own future so the carried validated
        // inputs (and therefore every `prepare` caller) stay compact.
        Box::pin(self.materialize_mcp_tools(
            &mut inputs.tool_access,
            &variable_values,
            &warning_context,
        ))
        .await?;
        let draft = self.assemble_prepared_run(inputs)?;
        Box::pin(finalize_prepared_run(draft)).await
    }

    /// Synchronous half of preparation: validation and resolution that need no
    /// async MCP materialization. The returned value is the compact state that
    /// crosses the MCP await boundary.
    fn prepare_sync_inputs(
        &self,
        command: AgentInvocationCommand,
        user_code: Option<String>,
        locale: Option<String>,
    ) -> Result<PreparedSyncInputs, AgentInvocationError> {
        let AgentInvocationCommand {
            run_code: requested_run_code,
            prompt: requested_prompt,
            workspace_code: requested_workspace_code,
            conversation_code: requested_conversation_code,
            agent_code: requested_agent_code,
            system_model_id: requested_system_model_id,
            system_agent_session_id: requested_system_agent_session_id,
            execution_scope_override,
            task_code: requested_task_code,
            model: requested_model,
            limits: requested_limits,
            tools: requested_tools,
            attachments: requested_attachments,
            page_context,
            navigation_domain_code,
            supports_user_input_requests,
            transcript_input_kind,
            transcript_input_metadata,
            message_sender_override,
        } = command;
        let prompt = requested_prompt
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                transcript_input_metadata
                    .as_ref()
                    .and_then(|metadata| metadata.get("annotations"))
                    .and_then(|value| value.as_array())
                    .filter(|items| !items.is_empty())
                    .map(|_| String::new())
            })
            .ok_or(AgentInvocationError::PromptRequired)?;
        let workspace_code = requested_workspace_code
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let workspace = if let Some(code) = workspace_code.as_deref() {
            let workspace = self
                .workspaces
                .get_workspace(code)
                .map_err(|_| AgentInvocationError::WorkspaceInvalid)?;
            if workspace.status != WorkspaceStatus::Active {
                return Err(AgentInvocationError::WorkspaceInvalid);
            }
            Some(workspace)
        } else if self.platform_scope {
            None
        } else {
            return Err(AgentInvocationError::WorkspaceRequired);
        };
        // Empty internal scope denotes absence; it is never looked up as a Workspace.
        let workspace_code = workspace
            .as_ref()
            .map(|workspace| workspace.workspace_code.as_str())
            .unwrap_or("");
        let execution_workspace_code = execution_scope_override
            .as_ref()
            .and_then(|scope| scope.workspace_code.as_deref())
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .unwrap_or(workspace_code);
        if !self.platform_scope && execution_workspace_code != workspace_code {
            return Err(AgentInvocationError::WorkspaceInvalid);
        }
        let execution_workspace = if execution_workspace_code.is_empty() {
            None
        } else {
            let value = self
                .workspaces
                .get_workspace(execution_workspace_code)
                .map_err(|_| AgentInvocationError::WorkspaceInvalid)?;
            if value.status != WorkspaceStatus::Active {
                return Err(AgentInvocationError::WorkspaceInvalid);
            }
            Some(value)
        };
        let resolved_agent = if workspace.is_some() && !self.platform_scope {
            resolve_invocation_agent(&self.management, workspace_code, requested_agent_code)?
        } else {
            self.management
                .resolve_platform_agent_runtime(requested_agent_code.as_deref())
                .map_err(|error| {
                    map_agent_error(requested_agent_code.as_deref().unwrap_or(""), error)
                })?
        };
        let model =
            resolve_invocation_model(&resolved_agent, requested_model, requested_system_model_id)?;
        let model_code = model.model_code.clone();
        let agent_kind = agent_kind_for_runtime(resolved_agent.runtime_type);
        let locale = invocation_locale(locale.as_deref());
        let run_code = requested_run_code.unwrap_or_else(generate_agent_run_code);
        eliteforge_agent_core::RunId::parse_str(&run_code)
            .map_err(|_| AgentInvocationError::RuntimeFailed("runCode must be a UUID".into()))?;
        let leases = self.tool_registry.framework_lease_guard(&run_code);
        let tool_access = self.resolve_tool_access(
            workspace_code,
            &resolved_agent.agent_code,
            &locale,
            requested_tools,
        )?;

        let limits = requested_limits.unwrap_or_else(|| {
            tool_access
                .policy
                .as_ref()
                .map(|policy| AgentRunLimits {
                    max_steps: policy.max_steps,
                    max_tool_calls: policy.max_tool_calls,
                    max_parallel_tool_calls: policy.max_parallel_tool_calls,
                })
                .unwrap_or_default()
        });
        let variables = if execution_workspace.is_some() {
            self.variables.runtime_variables(execution_workspace_code)
        } else {
            self.variables.platform_runtime_variables()
        }
        .map_err(AgentInvocationError::RuntimeVariableResolutionFailed)?
        .into_iter()
        .map(|variable| EffectiveVariable {
            key: variable.key,
            value: variable.value,
            source: variable.source,
            sensitive: variable.is_sensitive,
        })
        .collect::<Vec<_>>();
        let skills = if matches!(resolved_agent.runtime_type, AgentRuntimeType::React) {
            self.skills
                .effective_agent_skills(&resolved_agent.agent_code)
                .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?
                .into_iter()
                .filter(|skill| skill.assigned && skill.available)
                .map(|skill| EffectiveSkill {
                    skill_name: skill.skill_name,
                    description: skill.description.unwrap_or_default(),
                    instruction: None,
                    tool_names: Vec::new(),
                })
                .collect::<Vec<_>>()
        } else {
            vec![]
        };

        // Fresh native sessions are created after preparation. Keep memory enabled
        // while avoiding a goal lookup before the session exists.
        let goal_session = requested_conversation_code
            .as_deref()
            .filter(|_| !self.fresh_collaboration);
        let autonomous_goal = match (self.short_term_memory.as_ref(), goal_session) {
            (Some(memory), Some(session)) => memory
                .get_active_goal(session)
                .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?
                .is_some(),
            _ => false,
        };
        let supports_user_input_requests = supports_user_input_requests && !autonomous_goal;
        // An interactive chat run with a live session can surface in-flight
        // MCP elicitation; unattended/headless runs must use fallback endpoints.
        let interactive_mcp_run =
            supports_user_input_requests && requested_conversation_code.is_some();
        Ok(PreparedSyncInputs {
            prompt,
            workspace_code: workspace_code.to_owned(),
            workspace,
            execution_workspace,
            execution_scope_override,
            page_context,
            navigation_domain_code,
            requested_attachments,
            requested_conversation_code,
            requested_task_code,
            requested_system_agent_session_id: normalize_optional(
                requested_system_agent_session_id,
            ),
            supports_user_input_requests,
            interactive_mcp_run,
            user_code,
            resolved_agent,
            model,
            model_code,
            agent_kind,
            locale,
            run_code,
            leases,
            tool_access,
            limits,
            variables,
            skills,
            autonomous_goal,
            transcript_input_kind,
            transcript_input_metadata,
            message_sender_override,
        })
    }

    /// Synchronous half of preparation after MCP tool materialization: builds
    /// the complete run context, messages, prompt prefixes and memory snapshot.
    /// The headless-session adoption probe is returned as a pending candidate so
    /// the caller can await it without keeping the whole preparation state
    /// machine alive across the MCP await.
    fn apply_navigation_domain_prompt(
        &self,
        agent_code: &str,
        base_guidance: Option<String>,
        navigation_domain_code: Option<&str>,
    ) -> Option<String> {
        if !agent_code.eq_ignore_ascii_case(MAIN_AGENT_CODE) {
            return base_guidance;
        }
        let Some(domain_code) = navigation_domain_code
            .map(str::trim)
            .filter(|code| !code.is_empty())
        else {
            return base_guidance;
        };
        let Some(navigation) = self.navigation.as_ref() else {
            return base_guidance;
        };
        let Ok(domain) = navigation.get_domain(domain_code) else {
            return base_guidance;
        };
        if !domain.enabled {
            return base_guidance;
        }
        let custom = domain.main_agent_prompt.trim();
        match domain.main_agent_prompt_mode {
            crate::domain::navigation::DomainMainAgentPromptMode::Inherit => base_guidance,
            crate::domain::navigation::DomainMainAgentPromptMode::Append if !custom.is_empty() => {
                let block = format!(
                    "## Active Domain Instructions ({})\n\n{}",
                    domain.domain_code, custom
                );
                Some(match base_guidance {
                    Some(base) if !base.trim().is_empty() => format!("{base}\n\n{block}"),
                    _ => block,
                })
            }
            crate::domain::navigation::DomainMainAgentPromptMode::Override
                if !custom.is_empty() =>
            {
                Some(custom.to_owned())
            }
            _ => base_guidance,
        }
    }

    fn assemble_prepared_run(
        &self,
        inputs: PreparedSyncInputs,
    ) -> Result<PreparedRunDraft, AgentInvocationError> {
        let PreparedSyncInputs {
            prompt,
            workspace_code,
            workspace,
            execution_workspace,
            execution_scope_override,
            page_context,
            navigation_domain_code,
            requested_attachments,
            requested_conversation_code,
            requested_task_code,
            requested_system_agent_session_id,
            supports_user_input_requests,
            interactive_mcp_run: _,
            user_code,
            resolved_agent,
            model,
            model_code,
            agent_kind,
            locale,
            run_code,
            leases,
            tool_access,
            limits,
            variables,
            skills,
            autonomous_goal,
            transcript_input_kind,
            transcript_input_metadata,
            message_sender_override,
        } = inputs;
        let tool_assignment =
            tool_access
                .policy
                .as_ref()
                .map(|policy| crate::domain::agent::AgentToolAssignment {
                    mode: policy.tool_assignment_mode,
                    selected_category_codes: policy.selected_category_codes.clone(),
                    selected_tool_codes: policy.selected_tool_codes.clone(),
                    requested_tool_names: tool_access
                        .requested_tool_names
                        .iter()
                        .cloned()
                        .collect(),
                });
        let PreparedToolAccess {
            mut tools,
            mut effective_tools,
            run_skill_providers,
            dynamic_skill_names,
            ..
        } = tool_access;
        let topic_available = user_code.is_some()
            && execution_scope_override
                .as_ref()
                .and_then(|scope| scope.project_code.as_ref())
                .is_some()
            && self
                .framework_host
                .as_ref()
                .and_then(|host| host.topics())
                .is_some();
        if !topic_available {
            for catalog in [&mut tools, &mut effective_tools] {
                catalog.retain(|tool| tool.tool_name != "topic_read");
            }
        }
        if autonomous_goal {
            for catalog in [&mut tools, &mut effective_tools] {
                catalog.retain(|tool| {
                    !super::super::framework_runtime::goal_autonomy::interaction_call(
                        &tool.tool_name,
                    )
                });
            }
        }

        // Standalone registries create a default host with tools enabled.
        // chat_ask_user, tool discovery and the gateway are host infrastructure:
        // they stay ready regardless of optional tool provider switches.
        let gateway_enabled = matches!(resolved_agent.runtime_type, AgentRuntimeType::React);
        if gateway_enabled
            && requested_conversation_code.is_some()
            && supports_user_input_requests
            && tools
                .iter()
                .all(|tool| tool.tool_name != crate::application::agent::CHAT_ASK_USER_TOOL)
        {
            let ask_user = crate::application::agent::ask_user_definition(&locale);
            tools.push(ask_user.clone());
            effective_tools.push(ask_user);
        }

        let mut messages = Vec::new();
        let mut runtime_context_messages = Vec::new();
        let mut prompt_prefix_sources = Vec::new();
        let empty_runtime_prompt_values = HashMap::new();
        if matches!(resolved_agent.runtime_type, AgentRuntimeType::React) {
            let guidance = if workspace.is_some() && !self.platform_scope {
                self.management
                    .current_internal_agent_guidance(&workspace_code, &resolved_agent.agent_code)
            } else {
                self.management
                    .platform_internal_agent_policy(&resolved_agent.agent_code)
                    .map(|policy| {
                        (!policy.role_prompt.trim().is_empty()).then_some(policy.role_prompt)
                    })
            }
            .map_err(|_| {
                AgentInvocationError::RuntimeFailed("internal agent config load failed".into())
            })?;
            let guidance = self.apply_navigation_domain_prompt(
                &resolved_agent.agent_code,
                guidance,
                navigation_domain_code.as_deref(),
            );
            if let Some(guidance) = guidance {
                messages.push(
                    AgentMessage::system(guidance)
                        .with_instruction_origin(eliteforge_agent_core::InstructionOrigin::Agent),
                );
                prompt_prefix_sources.push(None);
            }
        }
        if gateway_enabled && requested_conversation_code.is_some() && supports_user_input_requests
        {
            messages.push(
                AgentMessage::system(managed_system_prompt(
                    self.prompt_service.as_ref(),
                    "chat.ask-user",
                    &empty_runtime_prompt_values,
                )?)
                .with_instruction_origin(eliteforge_agent_core::InstructionOrigin::Plugin),
            );
            prompt_prefix_sources
                .push(Some(managed_system_prompt_source("chat.ask-user", &locale)));
        }
        if gateway_enabled {
            // The gateway hides every wrapped tool behind discovery, so the
            // run instructions must carry the authorized domain inventory:
            // otherwise the model cannot see the scope of its own abilities.
            // Deriving it from the run's authorized tools (not the whole
            // catalog) keeps unauthorized domains invisible.
            let domain_records =
                authorized_domain_records(&self.management, &effective_tools, &locale);
            // Resolve fallback labels once, then give both prompt projection
            // and leased bindings the same run-owned taxonomy.
            let domain_labels: HashMap<_, _> = domain_records
                .iter()
                .map(|record| (record.tool_name.as_str(), record.domain_code.as_str()))
                .collect();
            for tool in tools.iter_mut().chain(effective_tools.iter_mut()) {
                if tool
                    .domain_code
                    .as_deref()
                    .is_none_or(|code| code.trim().is_empty())
                {
                    tool.domain_code = domain_labels
                        .get(tool.tool_name.as_str())
                        .map(|code| (*code).to_owned());
                }
            }
            let visible_domains =
                crate::application::agent::BusinessToolCatalog::domains_for_records(
                    &domain_records,
                    &locale,
                );
            runtime_context_messages.push(visible_domain_context(&visible_domains));
            messages.push(
                AgentMessage::system(managed_system_prompt(
                    self.prompt_service.as_ref(),
                    "agent.domain-discovery",
                    &empty_runtime_prompt_values,
                )?)
                .with_instruction_origin(eliteforge_agent_core::InstructionOrigin::Plugin),
            );
            prompt_prefix_sources.push(Some(managed_system_prompt_source(
                "agent.domain-discovery",
                &locale,
            )));
        }
        // Keep all trusted system instructions contiguous before user-role data
        // blocks, so HostRunState retains identity and role across model steps.
        for message in runtime_context_messages {
            messages.push(message);
            prompt_prefix_sources.push(None);
        }
        let mut prompt_prefix_messages = messages.clone();
        let mut user_prompt_message = user_prompt_message(prompt.clone(), &requested_attachments);
        crate::application::agent::page_context::record_snapshot(
            &mut user_prompt_message,
            page_context.as_ref(),
            &locale,
        );
        messages.push(user_prompt_message.clone());

        let local_directory = execution_scope_override
            .as_ref()
            .and_then(|scope| scope.local_directory.clone());
        let branch_name = execution_scope_override
            .as_ref()
            .and_then(|scope| scope.branch_name.clone());
        let task_code = requested_task_code;
        let time_zone = self
            .time_zone_override
            .as_deref()
            .and_then(|tz| crate::shared::time::parse_time_zone(tz).map(|parsed| parsed.name().to_owned()))
            .or_else(|| {
                execution_scope_override
                    .as_ref()
                    .and_then(|scope| scope.time_zone.as_deref())
                    .and_then(|tz| {
                        crate::shared::time::parse_time_zone(tz)
                            .map(|parsed| parsed.name().to_owned())
                    })
            })
            .or_else(|| self.profiles.as_ref().map(|p| p.active_time_zone()))
            .unwrap_or_else(|| crate::shared::time::DEFAULT_TIME_ZONE.to_owned());
        let started_at = chrono::Utc::now().to_rfc3339();
        let mut context = AgentRunContext {
            tool_execution_mode: if autonomous_goal {
                crate::domain::agent::ToolExecutionMode::AutoApprove
            } else {
                self.tool_execution_mode
            },
            system_agent_fast_mode: resolved_agent.system_fast_mode,
            collaboration_owner: self.collaboration_owner.clone(),
            agent_code: Some(resolved_agent.agent_code.clone()),
            auto_model_route: self.auto_model_route.clone(),
            conversation_code: requested_conversation_code.clone(),
            run_code: run_code.clone(),
            workspace_code: workspace_code.to_owned(),
            user_code: user_code.clone(),
            locale,
            time_zone: time_zone.clone(),
            request_id: None,
            stream_key: requested_conversation_code
                .clone()
                .or_else(|| Some(run_code.clone())),
            agent_kind,
            system_agent_session_id: None,
            model,
            variables,
            skills,
            tools,
            effective_tools,
            tool_assignment,
            execution_scope: execution_scope_override.unwrap_or(AgentExecutionScope {
                project_code: None,
                local_directory,
                branch_name,
                task_code: task_code.clone(),
                time_zone: Some(time_zone.clone()),
                allowed_local_directories: Vec::new(),
                ..Default::default()
            }),
            external_topic_snapshot: None,
            runtime_artifacts: None,
            run_skill_attachments: (!run_skill_providers.providers.is_empty()
                || !dynamic_skill_names.is_empty())
            .then(|| crate::domain::agent::RunSkillAttachments {
                providers: run_skill_providers,
                skill_names: dynamic_skill_names,
            }),
            message_sender_override,
            limits,
            messages: messages.into(),
            observations: Vec::new(),
            short_term_memory: None,
            started_at,
        };
        context.execution_scope.time_zone = Some(time_zone);
        // Revalidate inherited snapshots as well as fresh user submissions. Names
        // come from the workspace service, never from the browser or agent config.
        context.execution_scope.workspace_code = execution_workspace
            .as_ref()
            .map(|value| value.workspace_code.clone());
        context.execution_scope.workspace_name =
            execution_workspace.as_ref().map(|value| value.name.clone());
        if page_context.is_some() {
            context.execution_scope.page_context =
                crate::application::agent::page_context::normalized(page_context.as_ref());
        }
        if let Some(host) = &self.framework_host {
            host.prepare_working_directory(&mut context)
                .map_err(AgentInvocationError::RuntimeNotStarted)?;
            if context.agent_kind == crate::domain::agent::AgentKind::SystemCli
                && let (Some(service), Some(project), Some(user)) = (
                    host.topics(),
                    context.execution_scope.project_code.as_deref(),
                    context.user_code.as_deref(),
                ) {
                    context.external_topic_snapshot = Some(match service.get(user, project) {
                        Ok(memo) => crate::application::topic::external_snapshot(&memo),
                        Err(_) => {
                            "[涓婚淇℃伅涓嶅彲鐢紝璇峰嬁鍋囧畾宸茶鍙栦富棰樿祫鏂欍€俔".into()
                        }
                    });
                }
        }
        let runtime_selection = runtime_selection_for_agent(
            &resolved_agent,
            context.execution_scope.local_directory.clone(),
        )?;
        // Only DshHeadless runs probe whether an inherited native session can be
        // adopted; all other runtimes keep the requested session id as-is.
        let headless_session_probe = matches!(
            runtime_selection,
            RuntimeAdapterSelection::DshHeadless { .. }
        )
        .then(|| requested_system_agent_session_id.clone());
        let requested_system_agent_session_id = if headless_session_probe.is_some() {
            None
        } else {
            requested_system_agent_session_id
        };
        if let Some(message) =
            crate::application::agent::execution_context_message(
                &context.execution_scope,
                &context.locale,
                &context.time_zone,
                &context.started_at,
            )
        {
            prompt_prefix_messages.push(message.clone());
            prompt_prefix_sources.push(None);
            let index = context.messages.len().saturating_sub(1);
            std::sync::Arc::make_mut(&mut context.messages).insert(index, message);
        }
        if context.agent_kind == crate::domain::agent::AgentKind::React
            && let Some(inspector) = &self.directory_inspector
                && let Some(message) = crate::application::agent::project_instructions_message(
                    &context.execution_scope,
                    inspector.as_ref(),
                )
                .map_err(AgentInvocationError::RuntimeFailed)?
                {
                    prompt_prefix_messages.push(message.clone());
                    prompt_prefix_sources.push(None);
                    let index = context.messages.len().saturating_sub(1);
                    std::sync::Arc::make_mut(&mut context.messages).insert(index, message);
                }
        activate_short_term_memory(ShortTermMemoryActivation {
            short_term_memory: self.short_term_memory.as_ref(),
            context: &mut context,
            runtime_selection: &runtime_selection,
            requested_conversation_code: requested_conversation_code.as_deref(),
            agent_code: &resolved_agent.agent_code,
            prompt: &prompt,
            prompt_prefix_messages,
            prompt_prefix_sources,
            user_prompt_message: Some(user_prompt_message),
            input_kind: transcript_input_kind.as_deref(),
            input_metadata: transcript_input_metadata,
        })?;

        Ok(PreparedRunDraft {
            run: PreparedAgentRun {
                leases,
                run_code,
                conversation_code: context.conversation_code.clone(),
                workspace_code: context.workspace_code.clone(),
                user_code,
                task_code,
                agent_code: resolved_agent.agent_code,
                objective: prompt,
                model_code,
                requested_system_agent_session_id,
                runtime_selection,
                context,
            },
            headless_session_probe,
        })
    }
}

/// Validated invocation inputs produced before the MCP materialization await.
struct PreparedSyncInputs {
    prompt: String,
    workspace_code: String,
    workspace: Option<WorkspaceDetail>,
    execution_workspace: Option<WorkspaceDetail>,
    execution_scope_override: Option<AgentExecutionScope>,
    page_context: Option<AgentPageContext>,
    navigation_domain_code: Option<String>,
    requested_attachments: Vec<ChatMessageAttachment>,
    requested_conversation_code: Option<String>,
    requested_task_code: Option<String>,
    requested_system_agent_session_id: Option<String>,
    supports_user_input_requests: bool,
    interactive_mcp_run: bool,
    user_code: Option<String>,
    resolved_agent: ResolvedAgentRuntime,
    model: AgentModelConfig,
    model_code: String,
    agent_kind: AgentKind,
    locale: String,
    run_code: String,
    leases: crate::application::agent::tool_framework::FrameworkLeaseGuard,
    tool_access: PreparedToolAccess,
    limits: AgentRunLimits,
    variables: Vec<EffectiveVariable>,
    skills: Vec<EffectiveSkill>,
    autonomous_goal: bool,
    transcript_input_kind: Option<String>,
    transcript_input_metadata: Option<serde_json::Value>,
    message_sender_override: Option<eliteforge_agent_core::MessageSender>,
}

/// Synchronously assembled run, with the headless-session adoption probe still
/// pending. `headless_session_probe` is `Some(candidate)` only for
/// `DshHeadless` runs; every other run has its session id already resolved.
struct PreparedRunDraft {
    run: PreparedAgentRun,
    headless_session_probe: Option<Option<String>>,
}

async fn finalize_prepared_run(
    draft: PreparedRunDraft,
) -> Result<PreparedAgentRun, AgentInvocationError> {
    let PreparedRunDraft {
        mut run,
        headless_session_probe,
    } = draft;
    if let Some(candidate) = headless_session_probe {
        run.requested_system_agent_session_id = adopt_headless_session(candidate).await;
    }
    Ok(run)
}

/// A DshHeadless run may inherit a native session id only when that session can
/// actually be adopted; the probe reads provider state off the async runtime.
async fn adopt_headless_session(candidate: Option<String>) -> Option<String> {
    let session_id = candidate?;
    let probe_id = session_id.clone();
    let adoptable = tokio::task::spawn_blocking(move || {
        crate::application::session_import::providers::dsh::is_headless_adoptable_session(&probe_id)
    })
    .await
    .unwrap_or(true);
    adoptable.then_some(session_id)
}

fn resolve_invocation_agent(
    management: &AgentManagementService,
    workspace_code: &str,
    requested_agent_code: Option<String>,
) -> Result<ResolvedAgentRuntime, AgentInvocationError> {
    let normalized = normalize_optional(requested_agent_code);
    let requested_agent_code = normalized.as_deref();
    management
        .resolve_workspace_agent_runtime(workspace_code, requested_agent_code)
        .map_err(|error| map_agent_error(requested_agent_code.unwrap_or(MAIN_AGENT_CODE), error))
}

fn resolve_invocation_model(
    resolved_agent: &ResolvedAgentRuntime,
    requested_model: Option<AgentModelConfig>,
    requested_system_model_id: Option<String>,
) -> Result<AgentModelConfig, AgentInvocationError> {
    match resolved_agent.runtime_type {
        AgentRuntimeType::React => requested_model.ok_or(AgentInvocationError::ModelRequired),
        AgentRuntimeType::CodexExec
        | AgentRuntimeType::CodexAppServer
        | AgentRuntimeType::DshHeadless
        | AgentRuntimeType::AgyHeadless
        | AgentRuntimeType::OpenCodeRun
        | AgentRuntimeType::OpenCodeServe
        | AgentRuntimeType::OpenCodeAcp => {
            let model_name = resolved_agent
                .system_model_id
                .clone()
                .or_else(|| normalize_optional(requested_system_model_id))
                .ok_or(AgentInvocationError::ModelRequired)?;
            let mut config = build_system_runtime_model_config(&model_name, None);
            config.reasoning_effort = resolved_agent.system_reasoning_effort;
            Ok(config)
        }
    }
}

fn runtime_selection_for_agent(
    resolved_agent: &ResolvedAgentRuntime,
    local_directory: Option<String>,
) -> Result<RuntimeAdapterSelection, AgentInvocationError> {
    match resolved_agent.runtime_type {
        AgentRuntimeType::React => Ok(RuntimeAdapterSelection::React),
        AgentRuntimeType::CodexExec => Ok(RuntimeAdapterSelection::CodexExec {
            command_name: required_runtime_command_name(resolved_agent)?,
            working_directory: local_directory,
        }),
        AgentRuntimeType::DshHeadless => Ok(RuntimeAdapterSelection::DshHeadless {
            command_name: required_runtime_command_name(resolved_agent)?,
            working_directory: local_directory,
        }),
        AgentRuntimeType::AgyHeadless => Ok(RuntimeAdapterSelection::AgyHeadless {
            command_name: required_runtime_command_name(resolved_agent)?,
            working_directory: local_directory,
        }),
        AgentRuntimeType::OpenCodeRun => Ok(RuntimeAdapterSelection::OpenCodeRun {
            command_name: required_runtime_command_name(resolved_agent)?,
            working_directory: local_directory,
        }),
        AgentRuntimeType::CodexAppServer
        | AgentRuntimeType::OpenCodeServe
        | AgentRuntimeType::OpenCodeAcp => Err(AgentInvocationError::RuntimeFailed(format!(
            "agent `{}` runtime type `{}` is not configured for invocation",
            resolved_agent.agent_code,
            runtime_type_label(resolved_agent.runtime_type)
        ))),
    }
}
