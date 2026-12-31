mod ask_user;
mod coding_tools;
mod file_access;
mod platform_tools;
mod productivity_tools;
mod short_term_memory_tools;

pub(crate) use file_access::artifact_access_from_run;
pub(crate) use productivity_tools::office_format_decoders;

use crate::domain::agent::{EffectiveTool, Tool, ToolError, ToolRegistry};
use crate::{
    application::{
        automation::AutomationService, chat::ChatService, mcp::McpService, project::ProjectService,
        prompt::PromptService, resource::ResourceService,
        short_term_memory::ShortTermMemoryService, skill::SkillRegistryService, task::TaskService,
        topic::TopicService, variable::VariableService, workspace::WorkspaceService,
    },
    domain::agent::ToolCatalogRecord,
};

pub use ask_user::{CHAT_ASK_USER_TOOL, ask_user_definition};

pub fn tool_record_to_effective_tool(record: ToolCatalogRecord) -> EffectiveTool {
    EffectiveTool {
        tool_name: record.tool_name,
        domain_code: Some(record.domain_code),
        description: record.description,
        input_schema: record.input_schema,
        skill_name: None,
        required_variable_keys: Vec::new(),
    }
}

// The app bootstrap supplies the full service set through this public entry;
// changing its signature would require coordinated edits outside the agent scope.
#[allow(clippy::too_many_arguments)]
pub fn register_default_agent_tools(
    registry: &ToolRegistry,
    workspaces: WorkspaceService,
    automations: AutomationService,
    tasks: TaskService,
    skills: SkillRegistryService,
    variables: VariableService,
    resources: ResourceService,
    prompts: PromptService,
    mcp: McpService,
    short_term_memory: ShortTermMemoryService,
    chats: ChatService,
    projects: ProjectService,
    topics: TopicService,
) -> Result<(), ToolError> {
    let mut tools: Vec<std::sync::Arc<dyn Tool>> = platform_tools::platform_business_tools(
        platform_tools::PlatformToolServices {
            workspaces,
            automations,
            tasks,
            skills,
            variables,
            resources: resources.clone(),
            prompts,
            mcp,
            chats,
            projects,
            topics,
        },
    );
    tools.extend(coding_tools::coding_domain_tools(resources.clone()));
    tools.extend(productivity_tools::tools(resources.clone()));
    tools.extend(short_term_memory_tools::short_term_memory_tools(
        short_term_memory,
    ));

    for tool in tools {
        registry.register(tool)?;
    }
    Ok(())
}

pub fn register_platform_notification_tools(
    registry: &ToolRegistry,
    assistants: crate::application::assistant::AssistantService,
) -> Result<(), ToolError> {
    for tool in platform_tools::platform_notification_tools(assistants) {
        registry.register(tool)?;
    }
    Ok(())
}

pub(crate) fn framework_local_scope(
    context: &crate::domain::agent::AgentRunContext,
) -> Result<
    eliteforge_agent_official_plugin_tools_local::FileSystemToolsConfig,
    crate::domain::agent::ToolError,
> {
    let cwd = coding_tools::default_cwd_for_context(context);
    let roots = coding_tools::authorized_directories(context);
    let mut config = eliteforge_agent_official_plugin_tools_local::FileSystemToolsConfig::new(cwd)
        .with_authorized_roots(roots.clone())
        .with_authorized_symlinks(true)
        .with_max_edit_bytes(32 * 1024 * 1024);
    // Local mounts use their canonical root as workspace identity. A future
    // distributed pack must replace these with deployment-stable mount IDs.
    for root in roots {
        let canonical = crate::shared::path::canonicalize(&root)
            .map_err(|error| crate::domain::agent::ToolError::ExecutionFailed(error.to_string()))?;
        config = config.with_coordination_root(
            &canonical,
            "tron.local",
            canonical.to_string_lossy().into_owned(),
        );
    }
    Ok(config)
}

pub(crate) fn framework_file_reference(
    reference: serde_json::Value,
    context: &crate::domain::agent::AgentRunContext,
    resources: &crate::application::resource::ResourceService,
    max_bytes: usize,
) -> Result<
    eliteforge_agent_official_plugin_tools_local::ReferencedFile,
    crate::domain::agent::ToolError,
> {
    let source = file_access::resolve_input_file_bounded(
        &serde_json::json!({"fileRef":reference}),
        context,
        resources,
        max_bytes as u64,
    )?;
    if source.bytes.len() > max_bytes {
        return Err(crate::domain::agent::ToolError::ExecutionFailed(
            "attachment exceeds input limit".into(),
        ));
    }
    Ok(
        eliteforge_agent_official_plugin_tools_local::ReferencedFile {
            name: source.file_name,
            bytes: source.bytes,
            reference: source.reference,
        },
    )
}

/// Bounded range read used by `FileReferenceReader::read_range`. Session
/// attachments stream the requested range from ResourceService instead of
/// loading the whole file into memory.
pub(crate) fn framework_file_reference_range(
    reference: serde_json::Value,
    context: &crate::domain::agent::AgentRunContext,
    resources: &crate::application::resource::ResourceService,
    offset: u64,
    max_bytes: usize,
) -> Result<eliteforge_agent_core::ReferencedFileRange, crate::domain::agent::ToolError> {
    let locale = context.locale.as_str();
    match reference.get("kind").and_then(serde_json::Value::as_str) {
        Some("session_attachment") => {
            let attachment_code = reference
                .get("attachmentCode")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|code| !code.is_empty())
                .ok_or_else(|| {
                    crate::domain::agent::ToolError::ExecutionFailed(
                        tron_i18n::t!(
                            "agent_runtime.tool.file_ref.attachment_code_required",
                            locale = locale
                        )
                        .into_owned(),
                    )
                })?;
            let (record, start, bytes) = file_access::read_session_attachment_range(
                resources,
                context,
                attachment_code,
                offset,
                max_bytes as u64,
            )
            .map_err(|error| {
                crate::domain::agent::ToolError::ExecutionFailed(tron_i18n::t!(
                    "agent_runtime.tool.file_access.attachment_read_failed",
                    locale = locale,
                    attachment_code = attachment_code,
                    detail = error
                ))
            })?;
            Ok(eliteforge_agent_core::ReferencedFileRange {
                name: record.file_name.clone(),
                reference: serde_json::json!({
                    "kind": "session_attachment",
                    "attachmentCode": record.attachment_code,
                }),
                size_bytes: record.byte_size,
                offset: start,
                bytes,
            })
        }
        Some("offloaded_output") => {
            let id = reference
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let range = file_access::read_offloaded_output_range(context, id, offset, max_bytes)?;
            Ok(eliteforge_agent_core::ReferencedFileRange {
                name: range.file_name,
                reference: serde_json::json!({"kind": "offloaded_output", "id": id.trim()}),
                size_bytes: range.size_bytes,
                offset: range.offset,
                bytes: range.bytes,
            })
        }
        Some(kind) => Err(crate::domain::agent::ToolError::ExecutionFailed(
            tron_i18n::t!(
                "agent_runtime.tool.file_ref.range_read_unsupported",
                locale = locale,
                kind = kind
            ),
        )),
        None => Err(crate::domain::agent::ToolError::ExecutionFailed(
            tron_i18n::t!("agent_runtime.tool.file_ref.kind_required", locale = locale)
                .into_owned(),
        )),
    }
}

/// Resolve a delegated task directory using exactly the caller's path authority.
pub(crate) fn delegated_working_directory(
    context: &crate::domain::agent::AgentRunContext,
    raw: &str,
) -> Result<String, crate::domain::agent::ToolError> {
    let path = coding_tools::resolve_path(context, raw)?;
    std::fs::create_dir_all(&path).map_err(|error| {
        crate::domain::agent::ToolError::ExecutionFailed(format!(
            "could not prepare delegated working directory: {error}"
        ))
    })?;
    let canonical = crate::shared::path::canonicalize(&path)
        .map_err(|error| crate::domain::agent::ToolError::ExecutionFailed(error.to_string()))?;
    // Check resolved symlinks as well as lexical relative paths.
    coding_tools::resolve_path(context, &canonical.to_string_lossy())?;
    Ok(canonical.to_string_lossy().into_owned())
}
