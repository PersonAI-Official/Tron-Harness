use super::model::{HostExecution, HostRunState};
#[path = "tool_authority.rs"]
mod authority;
use crate::application::agent::tool_framework::FrameworkToolRegistryExt;
use crate::domain::agent::{ToolObservation, ToolRequest};
use async_trait::async_trait;
pub(super) use authority::{
    PlatformPermissionSource, ToolCatalogPolicy, map_authorized_descriptor,
};
use eliteforge_agent_core as fw;
use eliteforge_agent_official_plugin_tools_local as local;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Inputs for the product audit and observation hooks of one finished tool call.
pub(crate) struct ToolFinished<'a> {
    pub(crate) context: &'a mut crate::domain::agent::AgentRunContext,
    pub(crate) turn: &'a mut crate::application::agent::TurnStateAdapter,
    pub(crate) id: &'a str,
    pub(crate) provider_id: &'a str,
    pub(crate) observation: ToolObservation,
    pub(crate) failed: bool,
    pub(crate) batch: Option<&'a fw::ToolBatchItem>,
}

fn local_id(name: &str) -> Option<String> {
    static IDS: std::sync::OnceLock<BTreeMap<String, String>> = std::sync::OnceLock::new();
    IDS.get_or_init(|| {
        local::local_tool_catalog()
            .into_iter()
            .map(|tool| (tool.call_name, tool.id))
            .collect()
    })
    .get(name)
    .cloned()
}
pub(super) fn official_id(name: &str) -> Option<String> {
    // These identities are immutable. Rebuilding every descriptor and display
    // resource for each tool makes catalog construction quadratic.
    static IDS: std::sync::OnceLock<BTreeMap<String, String>> = std::sync::OnceLock::new();
    local_id(name).or_else(|| {
        IDS.get_or_init(|| {
            crate::application::agent::tool_catalog::official_remote_descriptors()
                .into_iter()
                .chain(eliteforge_agent_official_plugin_a2ui::tool_descriptors())
                .map(|tool| (tool.call_name, tool.id))
                .collect()
        })
        .get(name)
        .cloned()
    })
}
fn id(name: &str) -> String {
    official_id(name).unwrap_or_else(|| format!("tron.{name}"))
}

fn catalog_operation_kind(name: &str) -> Option<fw::ToolOperationKind> {
    static KINDS: std::sync::OnceLock<BTreeMap<String, fw::ToolOperationKind>> =
        std::sync::OnceLock::new();
    KINDS
        .get_or_init(|| {
            crate::application::agent::BusinessToolCatalog::list_tools(None, None, "en-US")
                .into_iter()
                .map(|tool| {
                    let kind = match tool.operation_kind {
                        crate::domain::agent::ToolOperationKind::Query => {
                            fw::ToolOperationKind::Query
                        }
                        crate::domain::agent::ToolOperationKind::Command => {
                            fw::ToolOperationKind::Command
                        }
                        crate::domain::agent::ToolOperationKind::Unknown => {
                            fw::ToolOperationKind::Unknown
                        }
                    };
                    (tool.tool_name, kind)
                })
                .collect()
        })
        .get(name)
        .copied()
}

fn visible(context: &crate::domain::agent::AgentRunContext) -> Vec<String> {
    // Gateway descriptors are framework infrastructure without a local tool id;
    // local exposure follows only the local business tool projection.
    context
        .tools
        .iter()
        .filter(|tool| !eliteforge_agent_core::is_gateway_call_name(&tool.tool_name))
        .map(|tool| id(&tool.tool_name))
        .collect()
}
fn failed(error: impl ToString) -> fw::ToolError {
    fw::ToolError::Failed(error.to_string())
}

/// Command tools exposed directly beside the gateway for every native run.
/// The Framework allowlist only selects already admitted bindings; it never
/// registers an executor or grants permission, so authorization and approval
/// still decide whether each ID is actually present.
pub(crate) const NATIVE_COMMAND_TOOLS: [(&str, &str); 3] = [
    ("system.command.exec", "command_exec"),
    ("system.command.task.stop", "command_exec_stop"),
    ("system.command.task.write", "command_exec_write"),
];

pub(crate) fn default_native_tool_ids() -> Vec<String> {
    NATIVE_COMMAND_TOOLS
        .iter()
        .map(|(id, _)| (*id).to_owned())
        .collect()
}

pub(crate) fn native_ids_from_scheme(names: impl IntoIterator<Item = String>) -> Vec<String> {
    names
        .into_iter()
        .map(|name| official_id(&name).unwrap_or(name))
        .collect()
}

pub(crate) fn native_tool_whitelist(
    ids: impl IntoIterator<Item = String>,
) -> fw::NativeToolWhitelist {
    let mut whitelist = fw::NativeToolWhitelist::new();
    whitelist.insert(eliteforge_agent_capability_official_local_first::tools::FILE_READ_TOOL_ID);
    let mut command_enabled = false;
    for id in ids {
        if id == "system.command.exec" {
            command_enabled = true;
        }
        whitelist.insert(id);
    }
    // The cursor/paging companion of `command_exec` is exposed natively
    // whenever the selected scheme exposes `command_exec`. This only selects
    // an already admitted, authorized binding; authority and approval still
    // come from the run's effective catalog and policy.
    if command_enabled {
        whitelist.insert("system.command.task.write".to_owned());
    }
    whitelist
}

/// Publish `WorkspaceFileAccessService` for the unified `file_read` tool when
/// the run has an authorized local directory scope.
pub(super) fn attach_workspace_file_access(
    host: &super::host::FrameworkHost,
    extensions: &mut fw::Extensions,
) {
    let backend = host.file_coordination_backend();
    extensions.insert(fw::WorkspaceFileAccessService(
        local::scoped_workspace_file_access(std::sync::Arc::new(LocalScope), backend),
    ));
}

/// Publish the storage services and trusted session set that framework
/// file-reference tools (`file_read`, `search_grep`, offloaded output
/// resolution) read from the run request extensions.
pub(super) async fn attach_artifact_runtime(
    host: &super::host::FrameworkHost,
    context: &crate::domain::agent::AgentRunContext,
    extensions: &mut fw::Extensions,
) -> Result<(), fw::AgentError> {
    let framework = host.storage_framework().await?;
    let services = framework.services()?;
    if let Some(store) =
        services
            .get::<eliteforge_agent_capability_official_local_first::tools::ArtifactStoreService>()
    {
        extensions.insert(
            eliteforge_agent_capability_official_local_first::tools::ArtifactStoreService(
                store.0.clone(),
            ),
        );
    }
    if let Some(lifecycle) = services.get::<fw::SessionLifecycleStoreService>() {
        extensions.insert(fw::SessionLifecycleStoreService(lifecycle.0.clone()));
        // Framework tools read the raw lifecycle store from run extensions.
        extensions.insert(lifecycle.0.clone());
    }
    // Current session plus the server-bound delegation origin; never a
    // model-supplied session identifier.
    extensions.insert(fw::AuthorizedArtifactSessions::new(
        context.authorized_artifact_sessions(),
    ));
    Ok(())
}

/// Attach the catalog domain to a binding so the gateway's `domainCode` search
/// can list it. Blank labels stay unlabeled, exactly like bindings the host
/// never classified; the binding's executor and exposure are preserved.
pub(super) fn label_domain(binding: fw::ToolBinding, domain_code: Option<&str>) -> fw::ToolBinding {
    match domain_code.map(str::trim).filter(|code| !code.is_empty()) {
        Some(code) => binding.with_domain_code(code.to_string()),
        None => binding,
    }
}

/// Host-owned tool -> capability-group map for one run.
///
/// Framework packs mint bindings the host never registers, so the host cannot
/// label them through `HarnessTools::lease`. Instead it publishes the run's
/// authorized taxonomy on the run request and the framework copies it onto
/// every wrapped inventory entry, which makes those tools listable through
/// `tool_search { "domainCode": .. }`.
///
/// Each authorized tool is keyed twice: by [`id`] (the stable descriptor id
/// this module builds, which is what the framework prefers) and by its
/// `tool_name`, because official pack bindings own descriptor ids the host
/// may not be able to derive. The catalog supplies the domain whenever the
/// run's own `EffectiveTool` carries none, so framework-pack and remote tools
/// resolve even when they never appear as product catalog records.
pub(super) fn tool_group_labels(
    context: &crate::domain::agent::AgentRunContext,
) -> fw::ToolGroupLabels {
    let mut labels = fw::ToolGroupLabels::new();
    let mut catalog_domains: Option<BTreeMap<String, String>> = None;
    for tool in context.authorized_tools() {
        let domain_code = match tool
            .domain_code
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
        {
            Some(code) => Some(code.to_string()),
            None => catalog_domains
                .get_or_insert_with(|| {
                    crate::application::agent::BusinessToolCatalog::list_tools(
                        None,
                        None,
                        &context.locale,
                    )
                    .into_iter()
                    .map(|record| (record.tool_name, record.domain_code))
                    .collect()
                })
                .get(&tool.tool_name)
                .cloned(),
        };
        let Some(code) = domain_code else {
            continue;
        };
        labels.set(id(&tool.tool_name), code.clone());
        labels.set(tool.tool_name.clone(), code);
    }
    labels
}

pub(crate) const COMMAND_ASYNC_AFTER_MS: u64 = 10_000;
const COMMAND_ASYNC_AFTER: std::time::Duration =
    std::time::Duration::from_millis(COMMAND_ASYNC_AFTER_MS);

pub(super) struct LocalScope;
#[async_trait]
impl local::LocalToolScopeProvider for LocalScope {
    async fn grant(&self, run: &fw::RunContext) -> Result<local::LocalToolGrant, fw::AgentError> {
        if run
            .extensions
            .get::<super::external::ExternalExecution>()
            .is_some()
        {
            return Ok(local::LocalToolGrant {
                terminal_owner: None,
                filesystem: local::FileSystemToolsConfig::new("."),
                commands: local::SystemCommandConfig::new().with_async_after(COMMAND_ASYNC_AFTER),
                tool_ids: BTreeSet::new(),
                call_names: BTreeMap::new(),
                exposed_tool_ids: None,
            });
        }
        let host = HostExecution::from_extensions(&run.extensions)?;
        let state = host.state.lock().await;
        let mut names = BTreeMap::new();
        let mut ids = BTreeSet::new();
        for tool in state.context.authorized_tools() {
            if let Some(id) = local_id(&tool.tool_name) {
                ids.insert(id.clone());
                names.insert(id, tool.tool_name.clone());
            }
        }
        // No filesystem/command authority is required for a model-only run.
        // The empty grant exposes no executor; never substitute this root for
        // a configured directory when any local capability is actually granted.
        let filesystem = if ids.is_empty() {
            local::FileSystemToolsConfig::new(".")
                .with_authorized_roots(Vec::<std::path::PathBuf>::new())
        } else {
            crate::application::agent::business_tools::framework_local_scope(&state.context)
                .map_err(|error| fw::AgentError::ToolSetup(error.to_string()))?
        };
        let shell = crate::application::shell_program::resolve_user_shell();
        Ok(local::LocalToolGrant {
            terminal_owner: Some(crate::application::agent::terminal_owner(
                &state.context.workspace_code,
                state.context.user_code.as_deref(),
                state
                    .context
                    .conversation_code
                    .as_deref()
                    .unwrap_or(&state.context.run_code),
            )),
            filesystem,
            commands: local::SystemCommandConfig::new()
                .with_shell(shell)
                .with_async_after(COMMAND_ASYNC_AFTER)
                .with_auto_capture_overflow(true),
            tool_ids: ids.clone(),
            call_names: names,
            exposed_tool_ids: Some(
                visible(&state.context)
                    .into_iter()
                    .filter(|id| ids.contains(id))
                    .collect(),
            ),
        })
    }
}

pub(super) struct HarnessTools;
#[async_trait]
impl fw::ToolProvider for HarnessTools {
    fn catalog_metadata(&self) -> Option<Vec<fw::ToolCatalogEntry>> {
        let mut entries =
            crate::application::agent::BusinessToolCatalog::list_tools(None, None, "en-US")
                .into_iter()
                .filter(|tool| official_id(&tool.tool_name).is_none())
                .map(|tool| fw::ToolCatalogEntry {
                    descriptor: fw::ToolDescriptor::new(
                        id(&tool.tool_name),
                        tool.tool_name,
                        tool.description,
                        tool.input_schema,
                    )
                    .with_operation_kind(match tool.operation_kind {
                        crate::domain::agent::ToolOperationKind::Query => {
                            fw::ToolOperationKind::Query
                        }
                        crate::domain::agent::ToolOperationKind::Command => {
                            fw::ToolOperationKind::Command
                        }
                        crate::domain::agent::ToolOperationKind::Unknown => {
                            fw::ToolOperationKind::Unknown
                        }
                    }),
                    domain_code: Some(tool.domain_code),
                    category: tool.category,
                })
                .collect::<Vec<_>>();
        let ask = crate::application::agent::ask_user_definition("en-US");
        entries.push(fw::ToolCatalogEntry {
            descriptor: fw::ToolDescriptor::new(
                id(&ask.tool_name),
                ask.tool_name,
                ask.description,
                ask.input_schema,
            )
            .with_operation_kind(fw::ToolOperationKind::Command)
            .with_single_input(),
            domain_code: Some("user_interaction".into()),
            category: Some(crate::application::agent::tool_catalog::builtin_category(
                "interaction",
            )),
        });
        Some(entries)
    }
    async fn lease(&self, run: &fw::RunContext) -> Result<fw::ToolLease, fw::AgentError> {
        if run
            .extensions
            .get::<super::external::ExternalExecution>()
            .is_some()
        {
            return Ok(fw::ToolLease::new(vec![]));
        }
        let host = HostExecution::from_extensions(&run.extensions)?;
        let mut state = host.state.lock().await;
        let leases = host
            .harness
            .framework_registry()
            .take_framework_leases(&state.context.run_code);
        let mut tools = Vec::new();
        // Catalog domains of the run's authorized tools, keyed by call name.
        // Framework-built bindings (MCP runtime leases and native product
        // tools alike) inherit the label here so `tool_search {"domainCode"}`
        // can list them; the original executor is untouched.
        let domain_codes = state
            .context
            .authorized_tools()
            .iter()
            .filter_map(|tool| {
                let code = tool
                    .domain_code
                    .as_deref()
                    .map(str::trim)
                    .filter(|code| !code.is_empty())?;
                Some((tool.tool_name.clone(), code.to_string()))
            })
            .collect::<BTreeMap<String, String>>();
        for mut lease in leases {
            // Transfer original resource callbacks to the run owner before filtering
            // bindings, so setup failures and close reports remain native.
            run.own_resources(std::mem::take(&mut lease.resources));
            for mut binding in std::mem::take(&mut lease.tools) {
                let offloaded_file_infrastructure =
                    authority::framework_offloaded_file_binding(&binding.descriptor);
                if !offloaded_file_infrastructure
                    && !state
                        .context
                        .is_tool_authorized(&binding.descriptor.call_name)
                    && state.context.tool_assignment.is_none()
                {
                    continue;
                }
                // `file_read` is host infrastructure exposed beside the gateway.
                binding.exposed &= offloaded_file_infrastructure
                    || state.context.tool_assignment.is_some()
                    || state
                        .context
                        .tools
                        .iter()
                        .any(|tool| tool.tool_name == binding.descriptor.call_name);
                // This witness comes from the original owned lease, never a
                // same-name EffectiveTool projection or synthetic executor.
                state.tool_catalog.insert(
                    binding.descriptor.call_name.clone(),
                    binding.descriptor.id.clone(),
                );
                // Copy the label before the binding moves, so the owned map is
                // never borrowed by the argument list of the relabel.
                let domain_code = domain_codes.get(&binding.descriptor.call_name).cloned();
                binding = label_domain(binding, domain_code.as_deref());
                tools.push(binding);
            }
        }
        for tool in state.context.authorized_tools() {
            // EffectiveTool is an ACL/schema projection, not an implementation.
            // Original SDK leases above retain their executor. Product wrappers
            // exist only for the selected registration or the human adapter.
            let implemented = tool.tool_name == crate::application::agent::CHAT_ASK_USER_TOOL
                || authority::has_product_implementation(
                    &host.harness.framework_registry(),
                    &state.context,
                    &tool.tool_name,
                );
            if !implemented
                || official_id(&tool.tool_name).is_some()
                || tools
                    .iter()
                    .any(|binding| binding.descriptor.call_name == tool.tool_name)
            {
                continue;
            }
            let mut binding = fw::ToolBinding::new(
                fw::ToolDescriptor::new(
                    id(&tool.tool_name),
                    &tool.tool_name,
                    &tool.description,
                    tool.input_schema.clone(),
                ),
                HarnessTool {
                    name: tool.tool_name.clone(),
                },
            );
            if let Some(kind) = catalog_operation_kind(&tool.tool_name) {
                binding.descriptor = binding.descriptor.with_operation_kind(kind);
            }
            binding.source.provider_id =
                Some(crate::application::agent::tool_catalog::HARNESS_TOOL_PROVIDER_ID.to_owned());
            if tool.tool_name == crate::application::agent::CHAT_ASK_USER_TOOL {
                binding.descriptor = binding
                    .descriptor
                    .with_operation_kind(fw::ToolOperationKind::Command);
                binding.category = Some(crate::application::agent::tool_catalog::builtin_category(
                    "interaction",
                ));
            }
            // These operations edit one document or change the current interaction/
            // execution scope. All other product and remote tools use batch input.
            if matches!(
                tool.tool_name.as_str(),
                "chat_ask_user"
                    | "worktree_create"
                    | "worktree_select"
                    | "word_create"
                    | "word_replace_text"
                    | "excel_write"
                    | "chat_attachment_save"
                    | "terminal_write"
            ) {
                binding.descriptor = binding.descriptor.with_single_input();
            }
            binding.exposed = state
                .context
                .tools
                .iter()
                .any(|candidate| candidate.tool_name == tool.tool_name);
            // Match Tron's configured parallel execution policy. Catalog authority
            // and side effects remain checked again at the native service boundary.
            binding.parallel_safe = tool.tool_name != crate::application::agent::CHAT_ASK_USER_TOOL;
            // Carry the catalog domain so the gateway can list this product
            // tool under its capability group, not only by keyword.
            binding = label_domain(binding, tool.domain_code.as_deref());
            tools.push(binding);
        }
        Ok(fw::ToolLease::new(tools))
    }
}
struct HarnessTool {
    name: String,
}
#[async_trait]
impl fw::Tool for HarnessTool {
    async fn call(
        &self,
        arguments: Value,
        run: &fw::RunContext,
    ) -> Result<fw::ToolOutput, fw::ToolError> {
        let host = HostExecution::from_extensions(&run.extensions).map_err(failed)?;
        let identity = run
            .extensions
            .get::<fw::ToolCallIdentity>()
            .ok_or_else(|| failed("missing Framework tool identity"))?;
        if self.name == crate::application::agent::CHAT_ASK_USER_TOOL {
            if run.extensions.get::<fw::CallerInteractionScope>().is_some() {
                return Err(failed(
                    "delegated runs must use ask_caller instead of asking the user directly",
                ));
            }
            let input = serde_json::from_value(arguments).map_err(failed)?;
            let interaction =
                eliteforge_agent_official_plugin_tools_human::AskUserTool::request(input)
                    .map_err(failed)?;
            let mut question = interaction
                .presentation
                .clone()
                .ok_or_else(|| failed("question presentation is missing"))?;
            question["frameworkInteractionId"] = interaction.id.to_string().into();
            return Ok(fw::ToolOutput::text(question.to_string()).request_input(interaction));
        }
        let mut context = host.state.lock().await.context.clone();
        // Offloaded-output references are resolved by business tools that only
        // receive `AgentRunContext`; attach the run-scoped, ownership-checking
        // reader built from this run's framework services.
        context.runtime_artifacts =
            crate::application::agent::business_tools::artifact_access_from_run(run);
        let registry = host.harness.framework_registry();
        let harness = host.harness.clone();
        let name = self.name.clone();
        let invocation = identity.invocation_id.clone();
        let activity_id = invocation.clone();
        let progress_context = context.clone();
        let progress_name = name.clone();
        let progress_run = run.clone();
        let progress = std::sync::Arc::new(move |line: String| {
            emit_tool_progress(&progress_run, &activity_id, &progress_name, &line);
            harness.framework_tool_activity(&progress_context, &activity_id, &progress_name, &line)
        });
        let execution = crate::application::agent::tool_framework::execute(
            &registry,
            ToolRequest {
                tool_name: name,
                input: arguments,
                invocation_id: Some(invocation),
            },
            context,
            run,
            progress,
        )
        .await;
        let execution = match execution {
            Ok(result) => result,
            Err(error) => return Ok(fw::ToolOutput::error(error.to_string())),
        };
        let mut state = host.state.lock().await;
        let HostRunState { context, turn, .. } = &mut *state;
        // Tool results no longer mutate run-time tool exposure: the gateway
        // owns discovery and the effective catalog owns authority.
        let _ = (context, turn);
        let output = if execution.media.is_empty() {
            fw::ToolOutput::text(execution.observation.output)
        } else {
            let mut blocks = Vec::with_capacity(1 + execution.media.len() * 2);
            blocks.push(fw::ContentBlock::Text {
                text: execution.observation.output,
            });
            for item in execution.media {
                let estimated_tokens = crate::domain::agent::estimate_base64_image_tokens(
                    &item.mime_type,
                    &item.base64_data,
                    crate::domain::agent::ImageTokenModelFamily::Generic,
                );
                if !item.label.trim().is_empty() {
                    blocks.push(fw::ContentBlock::Text {
                        text: item.label.clone(),
                    });
                }
                blocks.push(fw::ContentBlock::Media {
                    media: fw::MediaContent {
                        mime_type: item.mime_type,
                        source: fw::MediaSource::Base64(item.base64_data),
                        name: (!item.label.trim().is_empty()).then_some(item.label),
                        estimated_tokens: Some(estimated_tokens),
                    },
                });
            }
            fw::ToolOutput::text(fw::Content(blocks))
        };
        Ok(output)
    }
}

pub(super) struct ToolAudit;
#[async_trait]
impl fw::ToolMiddleware for ToolAudit {
    async fn intercept(
        &self,
        invocation: &fw::ToolInvocationContext<'_>,
        next: fw::ToolNext<'_>,
    ) -> Result<fw::ToolOutput, fw::ToolError> {
        let host = HostExecution::from_extensions(&invocation.run.extensions).map_err(failed)?;
        let mut state = host.state.lock().await;
        state
            .started_tool_calls
            .insert(invocation.invocation_id.to_string());
        host.harness
            .framework_tool_started(
                &state.context,
                invocation.invocation_id,
                &invocation.descriptor.call_name,
                &invocation.call.arguments,
                invocation
                    .run
                    .extensions
                    .get::<fw::ToolBatchItem>()
                    .as_deref(),
            )
            .map_err(failed)?;
        let batch_item = invocation.run.extensions.get::<fw::ToolBatchItem>();
        let source_call_id = batch_item
            .as_ref()
            .map_or(invocation.call.id.as_str(), |item| {
                item.parent_call_id.as_str()
            });
        let input_error = state
            .context
            .messages
            .iter()
            .rev()
            .flat_map(|message| &message.parts)
            .find_map(|part| {
                if let crate::domain::agent::AgentMessagePart::ToolCall {
                    call_id: Some(id),
                    input_error,
                    ..
                } = part
                    && id == source_call_id {
                        return input_error.clone();
                    }
                None
            });
        drop(state);
        if let Some(error) = input_error {
            return Ok(fw::ToolOutput::error(format!(
                "tool input is invalid: {error}"
            )));
        }
        next.run().await
    }
}

#[async_trait]
impl fw::ToolResultProcessor for ToolAudit {
    async fn process(
        &self,
        invocation: &fw::ToolInvocationContext<'_>,
        mut result: fw::ToolOutput,
    ) -> Result<fw::ToolOutput, fw::AgentError> {
        let host = HostExecution::from_extensions(&invocation.run.extensions)?;
        let mut state = host.state.lock().await;
        if !state
            .started_tool_calls
            .contains(invocation.invocation_id)
        {
            state
                .started_tool_calls
                .insert(invocation.invocation_id.to_string());
            host.harness
                .framework_tool_started(
                    &state.context,
                    invocation.invocation_id,
                    &invocation.call.call_name,
                    &invocation.call.arguments,
                    invocation
                        .run
                        .extensions
                        .get::<fw::ToolBatchItem>()
                        .as_deref(),
                )
                .map_err(|error| fw::AgentError::Run(error.to_string()))?;
        }
        let batch_item = invocation.run.extensions.get::<fw::ToolBatchItem>();
        let source_call_id = batch_item
            .as_ref()
            .map_or(invocation.call.id.as_str(), |item| {
                item.parent_call_id.as_str()
            });
        let input_error = state
            .context
            .messages
            .iter()
            .rev()
            .flat_map(|message| &message.parts)
            .find_map(|part| {
                if let crate::domain::agent::AgentMessagePart::ToolCall {
                    call_id: Some(id),
                    input_error,
                    ..
                } = part
                    && id == source_call_id {
                        return input_error.clone();
                    }
                None
            });
        if let Some(error) = input_error {
            result = fw::ToolOutput::error(format!("tool input is invalid: {error}"));
        } else if result.is_error
            && result.content.protocol_text() == "Tool arguments do not match input schema"
        {
            let expected_schema = invocation
                .descriptor
                .model_input_schema
                .as_ref()
                .unwrap_or(&invocation.descriptor.input_schema);
            let validation = fw::compile_schema(expected_schema)
                .ok()
                .map(|schema| {
                    schema
                        .iter_errors(&invocation.call.arguments)
                        .take(8)
                        .map(|error| {
                            let path = format_schema_error_path(error.instance_path().as_str());
                            if path.is_empty() {
                                error.to_string()
                            } else {
                                format!("{path}: {error}")
                            }
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let parameters_hint = "Check the listed field(s) and values; pass object/array parameters as JSON values, not quoted JSON strings.";
            let detail = format!(" Field errors: {}.", validation.join("; "));
            result = match (batch_item, validation.is_empty()) {
                (Some(item), false) => fw::ToolOutput::error(format!(
                    "Batch item items[{}] does not match the schema for one batch entry. The complete call must keep {{\"items\":[...]}}; this schema validates only one items[] entry.{} {parameters_hint}",
                    item.index, detail
                )),
                (Some(item), true) => fw::ToolOutput::error(format!(
                    "Batch item items[{}] does not match the schema for one batch entry. The complete call must keep {{\"items\":[...]}}; this schema validates only one items[] entry. Check required fields, enum values, and parameter types (pass object/array parameters as JSON values, not quoted JSON strings). Expected schema for items[{}]: {expected_schema}",
                    item.index, item.index
                )),
                (None, false) => fw::ToolOutput::error(format!(
                    "Tool arguments do not match input schema.{} {parameters_hint}",
                    detail
                )),
                (None, true) => fw::ToolOutput::error(format!(
                    "Tool arguments do not match input schema. Check required fields, enum values, and parameter types (pass object/array parameters as JSON values, not quoted JSON strings). Expected input schema: {expected_schema}"
                )),
            };
        } else if invocation.descriptor.id == "unavailable"
            && result.content.protocol_text() == "Tool is not exposed for this stage"
        {
            // The native loop already rejected this call without executing it.
            // Only refine missing-binding errors. Malformed gateway envelopes,
            // batch validation and budget errors must retain their real cause.
            // Preserve the product distinction between an absent registration
            // and a registered/native binding which is currently unavailable.
            let gateway = state
                .tool_catalog
                .get(fw::TOOL_EXECUTE_CALL_NAME)
                .is_some_and(|id| id == fw::TOOL_EXECUTE_ID);
            let diagnostic = if let Some(tool_id) = state.tool_catalog.get(&invocation.call.call_name)
            {
                if gateway
                    && state.context.is_tool_authorized(&invocation.call.call_name)
                    && state
                        .context
                        .tools
                        .iter()
                        .any(|tool| tool.tool_name == invocation.call.call_name)
                    && !invocation.run.is_tool_revoked(tool_id)
                {
                    Some(format!(
                        "tool `{}` is not exposed for direct calls; invoke it via `{}` with {{\"tool\":\"{}\",\"arguments\":...}}",
                        invocation.call.call_name,
                        fw::TOOL_EXECUTE_CALL_NAME,
                        invocation.call.call_name,
                    ))
                } else {
                    None
                }
            } else {
                host.harness
                    .framework_registry()
                    .resolve_allowed(
                        &ToolRequest {
                            tool_name: invocation.call.call_name.clone(),
                            input: invocation.call.arguments.clone(),
                            invocation_id: Some(invocation.invocation_id.into()),
                        },
                        &state.context,
                    )
                    .err()
                    .map(|error| error.to_string())
            };
            result =
                fw::ToolOutput::error(diagnostic.unwrap_or_else(|| {
                    format!("tool `{}` is not allowed", invocation.call.call_name)
                }));
        }
        let output = result.content.protocol_text_without_media();
        if result.is_error {
            state.last_tool_failure = Some(format!("{}: {}", invocation.call.call_name, output));
        }
        let HostRunState {
            context,
            turn,
            tool_catalog,
            ..
        } = &mut *state;
        host.harness
            .framework_tool_finished(ToolFinished {
                context: &mut *context,
                turn: &mut *turn,
                id: invocation.invocation_id,
                provider_id: &invocation.call.id,
                observation: ToolObservation {
                    tool_name: invocation.call.call_name.clone(),
                    output,
                },
                failed: result.is_error,
                batch: invocation
                    .run
                    .extensions
                    .get::<fw::ToolBatchItem>()
                    .as_deref(),
            })
            .map_err(|error| fw::AgentError::Run(error.to_string()))?;
        // Product audit is a separate projection. Preserve native Content,
        // including Media/Resource blocks and their token accounting.
        // In gateway mode context.tools is the public transport pair, not
        // the activation state of inner tools. Projecting it back would hide
        // every inner tool after the first result (including search). Native
        // exposure effects remain authoritative and pass through unchanged.
        let gateway = tool_catalog
            .get(fw::TOOL_EXECUTE_CALL_NAME)
            .is_some_and(|id| id == fw::TOOL_EXECUTE_ID);
        if !gateway && matches!(result.effect, fw::ToolEffect::Continue) {
            result.effect = fw::ToolEffect::SetExposedTools(
                context
                    .tools
                    .iter()
                    .filter_map(|tool| tool_catalog.get(&tool.tool_name).cloned())
                    .collect(),
            );
        }
        Ok(result)
    }
}

/// Render a JSON Pointer as a readable field path (for example
/// `sheets[0].cells[0].column`) so validation failures identify the bad field.
fn format_schema_error_path(pointer: &str) -> String {
    let mut path = String::new();
    for segment in pointer.trim_start_matches('/').split('/') {
        if segment.is_empty() {
            continue;
        }
        if segment.bytes().all(|byte| byte.is_ascii_digit()) {
            path.push('[');
            path.push_str(segment);
            path.push(']');
        } else {
            if !path.is_empty() {
                path.push('.');
            }
            path.push_str(&segment.replace("~1", "/").replace("~0", "~"));
        }
    }
    path
}

pub(super) struct AttachmentReader(pub crate::application::resource::ResourceService);
#[async_trait]
impl local::FileReferenceReader for AttachmentReader {
    async fn read(
        &self,
        reference: Value,
        max_bytes: usize,
        run: &fw::RunContext,
    ) -> Result<local::ReferencedFile, fw::ToolError> {
        let host = HostExecution::from_extensions(&run.extensions).map_err(failed)?;
        let mut context = host.state.lock().await.context.clone();
        context.runtime_artifacts =
            crate::application::agent::business_tools::artifact_access_from_run(run);
        let resources = self.0.clone();
        tokio::task::spawn_blocking(move || {
            crate::application::agent::business_tools::framework_file_reference(
                reference, &context, &resources, max_bytes,
            )
        })
        .await
        .map_err(failed)?
        .map_err(failed)
    }

    async fn read_range(
        &self,
        reference: Value,
        offset: u64,
        max_bytes: usize,
        run: &fw::RunContext,
    ) -> Result<fw::ReferencedFileRange, fw::ToolError> {
        let host = HostExecution::from_extensions(&run.extensions).map_err(failed)?;
        let mut context = host.state.lock().await.context.clone();
        context.runtime_artifacts =
            crate::application::agent::business_tools::artifact_access_from_run(run);
        let resources = self.0.clone();
        tokio::task::spawn_blocking(move || {
            crate::application::agent::business_tools::framework_file_reference_range(
                reference, &context, &resources, offset, max_bytes,
            )
        })
        .await
        .map_err(failed)?
        .map_err(failed)
    }
}

fn emit_tool_progress(run: &fw::RunContext, invocation_id: &str, name: &str, line: &str) {
    let parent = run.extensions.get::<fw::ToolBatchItem>();
    let visible_invocation_id = parent
        .as_ref()
        .map(|item| item.parent_invocation_id.to_string())
        .unwrap_or_else(|| invocation_id.into());
    run.emit_output(fw::OutputEvent::ActivitySnapshot {
        id: invocation_id.into(),
        activity_type: "tron.tool.progress".into(),
        content: serde_json::Map::from_iter([
            ("toolCallId".into(), visible_invocation_id.into()),
            ("toolName".into(), name.into()),
            ("line".into(), line.into()),
            (
                "batch".into(),
                serde_json::to_value(parent.as_deref()).expect("batch identity serializes"),
            ),
        ]),
    });
}

pub(super) struct CommandProgress {
    pub harness: crate::application::agent::runtime::ReactAgent,
    pub context: crate::domain::agent::AgentRunContext,
}
impl local::CommandProgressSink for CommandProgress {
    fn chunk(&self, run: &fw::RunContext, stream: &str, text: &str) {
        if let Some(identity) = run.extensions.get::<fw::ToolCallIdentity>() {
            let name = self
                .context
                .authorized_tools()
                .iter()
                .find(|tool| {
                    official_id(&tool.tool_name).as_deref() == Some(identity.tool_id.as_str())
                })
                .map(|tool| tool.tool_name.as_str())
                .unwrap_or("command_exec");
            for line in text.lines() {
                let line = if stream == "stderr" {
                    format!("[stderr] {line}")
                } else {
                    line.into()
                };
                emit_tool_progress(run, &identity.invocation_id, name, &line);
                self.harness.framework_tool_activity(
                    &self.context,
                    &identity.invocation_id,
                    name,
                    &line,
                );
            }
        }
    }
}
