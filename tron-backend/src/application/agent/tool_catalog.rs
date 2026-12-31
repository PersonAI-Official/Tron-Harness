mod definitions;
mod localization;

use std::collections::BTreeMap;

use crate::{
    domain::agent::{ToolCatalogRecord, ToolDomainRecord},
    shared::locale::SupportedLocale,
};

use self::{
    definitions::tool_definitions,
    localization::{localize_domain_record, localize_tool_record},
};

#[derive(Default)]
pub struct BusinessToolCatalog;

pub(crate) const HARNESS_TOOL_PROVIDER_ID: &str = "HarnessTools";

/// Legacy workspace tool assignments resolve to PersonAI-specific implementations.
pub(crate) fn assistant_tool_replacement(code: &str) -> Option<&'static str> {
    match code {
        "todo.update" => Some("assistant.todo_update"),
        "task.get" => Some("assistant.task_get"),
        "task.page" => Some("assistant.task_page"),
        "task.create" => Some("assistant.task_create"),
        "task.update" => Some("assistant.task_update"),
        "task.delete" => Some("assistant.task_delete"),
        "task.restore" => Some("assistant.task_restore"),
        _ => None,
    }
}

pub(crate) fn assistant_workspace_tool(tool: &ToolCatalogRecord) -> bool {
    tool.tool_code == "todo.update"
        || tool
            .input_schema
            .pointer("/properties/workspaceCode")
            .is_some()
        || matches!(
            tool.domain_code.as_str(),
            "harness_resource"
                | "harness_variable"
                | "harness_automation"
                | "harness_workspace"
                | "harness_project"
                | "harness_topic"
                | "harness_session"
                | "harness_prompt"
                | "harness_mcp"
                | "harness_notification"
                | "harness_worktree"
                | "chat_attachment"
                | "word"
                | "excel"
        )
}

pub(crate) fn is_fixed_code(code: &str) -> bool {
    static CODES: std::sync::OnceLock<std::collections::HashSet<String>> =
        std::sync::OnceLock::new();
    CODES
        .get_or_init(|| BusinessToolCatalog::tool_codes().into_iter().collect())
        .contains(code)
}

pub(crate) fn localize_plugin_display(record: &mut ToolCatalogRecord) {
    if let Some(display) = &record.display {
        let resolved = display.resolve(&record.name, &record.description, &record.input_schema);
        record.name = resolved.name;
        record.description = resolved.description;
        record.input_schema = resolved.input_schema;
    }
}

pub(crate) fn builtin_category(code: &str) -> eliteforge_agent_core::ToolCategory {
    let key = match code {
        "tron.platform" => Some("agent.toolCatalog.categories.platform"),
        "tron.assistant" => Some("agent.toolCatalog.categories.assistant"),
        "system.command" => Some("agent.toolCatalog.categories.system_command"),
        "document.media" => Some("agent.toolCatalog.categories.document_media"),
        "network" => Some("agent.toolCatalog.categories.network"),
        "agent.collaboration" => Some("agent.toolCatalog.categories.collaboration"),
        "interaction" => Some("agent.toolCatalog.categories.interaction"),
        "execution" => Some("agent.toolCatalog.categories.execution"),
        "tron.connector.tools.platform" => Some("agent.toolCatalog.categories.connector_platform"),
        _ => None,
    };
    let names = match key {
        Some(key) => [(
            SupportedLocale::EnUs.as_str().to_string(),
            tron_i18n::t!(key, locale = SupportedLocale::EnUs).into_owned(),
        )],
        None => [(SupportedLocale::EnUs.as_str().to_string(), code.to_string())],
    }
    .into_iter()
    .collect();
    eliteforge_agent_core::ToolCategory::new(code, names)
}

impl BusinessToolCatalog {
    /// Runtime MCP tools are identified by their `mcp.<server>` domain; they keep
    /// the `tron.platform` category for presentation and category-based filters.
    pub fn is_mcp_tool(tool: &ToolCatalogRecord) -> bool {
        tool.domain_code.starts_with("mcp.")
    }

    /// Boundary of `AllPlatformTools`: only Tron platform tools, excluding MCP.
    ///
    /// Only `tron.platform` business tools qualify. Coding, terminal, filesystem,
    /// Word/Excel, web, connector and PersonAI tools belong to other categories
    /// and are deliberately excluded. MCP tools are excluded from the boundary
    /// even though their runtime record carries `tron.platform`: their runtime
    /// authority is admitted independently by `mcpAccessMode`.
    pub fn is_platform_tool(tool: &ToolCatalogRecord) -> bool {
        tool.category
            .as_ref()
            .is_some_and(|category| category.code == "tron.platform")
            && !Self::is_mcp_tool(tool)
    }

    pub fn domains(locale: &str) -> Vec<ToolDomainRecord> {
        Self::domains_for_records(&Self::list_tools(None, None, locale), locale)
    }

    pub fn domains_for_records(
        records: &[ToolCatalogRecord],
        _locale: &str,
    ) -> Vec<ToolDomainRecord> {
        let locale = SupportedLocale::EnUs;
        let mut grouped = BTreeMap::<String, Vec<&ToolCatalogRecord>>::new();
        for tool in records {
            grouped
                .entry(tool.domain_code.clone())
                .or_default()
                .push(tool);
        }

        grouped
            .into_iter()
            .map(|(domain_code, items)| localize_domain_record(locale, &domain_code, &items))
            .collect()
    }

    pub fn list_tools(
        domain_code: Option<&str>,
        search: Option<&str>,
        _locale: &str,
    ) -> Vec<ToolCatalogRecord> {
        let locale = SupportedLocale::EnUs;
        let normalized_domain = domain_code
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_ascii_lowercase());
        let normalized_search = search
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_ascii_lowercase());

        tool_definitions()
            .into_iter()
            .map(|definition| localize_tool_record(locale, definition))
            .chain(official_remote_records())
            .filter(|tool| {
                normalized_domain
                    .as_ref()
                    .is_none_or(|target| tool.domain_code.eq_ignore_ascii_case(target))
            })
            .filter(|tool| {
                normalized_search.as_ref().is_none_or(|query| {
                    format!(
                        "{} {} {} {} {}",
                        tool.tool_code,
                        tool.domain_code,
                        tool.name,
                        tool.description,
                        tool.module_owner
                    )
                    .to_ascii_lowercase()
                    .contains(query)
                })
            })
            .collect()
    }

    pub fn tool(tool_code: &str, _locale: &str) -> Option<ToolCatalogRecord> {
        if let Some(tool) = official_remote_records()
            .into_iter()
            .find(|t| t.tool_code.eq_ignore_ascii_case(tool_code))
        {
            return Some(tool);
        }
        let definition = Self::tool_definition(tool_code)?;
        Some(localize_tool_record(SupportedLocale::EnUs, definition))
    }

    pub fn tool_codes() -> Vec<String> {
        tool_definitions()
            .into_iter()
            .map(|tool| tool.tool_code.to_string())
            .chain(
                official_remote_descriptors()
                    .into_iter()
                    .map(|tool| tool.id),
            )
            .collect()
    }

    fn tool_definition(tool_code: &str) -> Option<definitions::ToolCatalogDefinition> {
        let code = tool_code.trim();
        if code.is_empty() {
            return None;
        }
        tool_definitions()
            .into_iter()
            .find(|tool| tool.tool_code.eq_ignore_ascii_case(code))
    }
}

pub(crate) use localization::{materialize_schema, translate};

pub(crate) fn official_remote_descriptors() -> Vec<eliteforge_agent_core::ToolDescriptor> {
    let mut tools = eliteforge_agent_capability_official_personai::personai_tool_catalog();
    tools.push(eliteforge_agent_official_plugin_tools_web::web_read_descriptor());
    tools.extend(
        eliteforge_agent_connector::connector_tool_catalog()
            .into_iter()
            .map(|entry| entry.descriptor),
    );
    tools.push(crate::application::topic::topic_read_tool_descriptor());
    tools
}
pub(super) fn is_official_remote_source(source: &eliteforge_agent_core::ToolSource) -> bool {
    matches!(
        source.pack_id.as_deref(),
        Some("framework.personai" | "framework.media" | "framework.web" | "framework.connector")
    ) || matches!(
        source.plugin_id.as_deref(),
        Some(
            "capability.personai"
                | "framework.media.tools"
                | "framework.web.tools"
                | "tron.connector.tools"
        )
    ) || matches!(
        source.provider_id.as_deref(),
        Some("PersonAiToolProvider" | "MediaToolsPlugin" | "WebToolsPlugin" | "ConnectorTools")
    )
}

fn official_remote_records() -> Vec<ToolCatalogRecord> {
    use crate::domain::agent::{ToolAvailabilityState, ToolOperationKind};
    let source = |provider: &str, plugin: &str, pack: &str| eliteforge_agent_core::ToolSource {
        provider_id: Some(provider.into()),
        plugin_id: Some(plugin.into()),
        pack_id: Some(pack.into()),
        adapter_id: Some("tron.remote.tools".into()),
    };
    let mut entries =
        eliteforge_agent_capability_official_personai::personai_tool_catalog_with_categories()
            .into_iter()
            .map(|(tool, category)| {
                (
                    tool,
                    category,
                    source(
                        "PersonAiToolProvider",
                        "capability.personai",
                        "framework.personai",
                    ),
                )
            })
            .collect::<Vec<_>>();
    entries.push((
        eliteforge_agent_official_plugin_tools_web::web_read_descriptor(),
        eliteforge_agent_official_plugin_tools_web::web_tool_category(),
        source("WebToolsPlugin", "framework.web.tools", "framework.web"),
    ));
    entries.extend(
        eliteforge_agent_connector::connector_tool_catalog()
            .into_iter()
            .map(|entry| {
                (
                    entry.descriptor,
                    builtin_category("tron.connector.tools.platform"),
                    eliteforge_agent_core::ToolSource {
                        provider_id: Some("ConnectorTools".into()),
                        plugin_id: Some("tron.connector.tools".into()),
                        pack_id: Some("framework.connector".into()),
                        adapter_id: Some("tron.connector.tools".into()),
                    },
                )
            }),
    );
    entries.push((
        crate::application::topic::topic_read_tool_descriptor(),
        builtin_category("tron.platform"),
        eliteforge_agent_core::ToolSource {
            provider_id: Some("TopicTools".into()),
            plugin_id: Some("tron.connector.tools".into()),
            pack_id: None,
            adapter_id: Some("tron.connector.tools".into()),
        },
    ));
    entries
        .into_iter()
        .map(|(tool, category, source)| {
            let resolved = tool.resolve_display();
            let domain = if tool.call_name == "topic_read" {
                "harness_topic"
            } else if tool.call_name.starts_with("code_repo_") {
                "code_repo"
            } else if tool.call_name == "web_read" {
                "web_search"
            } else {
                "media"
            };
            ToolCatalogRecord {
                display: tool.display.clone(),
                tool_code: tool.id.clone(),
                tool_name: tool.call_name.clone(),
                domain_code: domain.into(),
                category: Some(category),
                source,
                name: resolved.name,
                description: resolved.description,
                operation_kind: match tool.operation_kind {
                    eliteforge_agent_core::ToolOperationKind::Query => ToolOperationKind::Query,
                    eliteforge_agent_core::ToolOperationKind::Command => ToolOperationKind::Command,
                    eliteforge_agent_core::ToolOperationKind::Unknown => ToolOperationKind::Unknown,
                },
                input_schema: resolved.input_schema,
                module_owner: if tool.call_name == "topic_read" {
                    "Tron"
                } else {
                    "Framework"
                }
                .into(),
                availability_state: ToolAvailabilityState::Available,
                sample_result_summary: String::new(),
            }
        })
        .collect()
}
