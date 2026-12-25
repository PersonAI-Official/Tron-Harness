//! Core runtime kernel pack (`framework.core`).
use super::{
    CORE_RUNTIME_PACK_ID, HostCapabilityPack, HostExtensionMeta, HostPackBuildContext,
    HostPackMeta, HostPluginMeta, PackLifecycle,
};
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use eliteforge_agent_core::ToolProvider;
use eliteforge_agent_framework::FrameworkBuilder;

pub(super) struct CoreRuntimePack;

/// User-facing and configurable core plugins surfaced in the capability detail view.
/// Always-on internal runtime plumbing (`ReactPlugin`, `GoalPlugin`, `AgUiPlugin`,
/// `HttpDeclarationFactoryPlugin`, `ModelRuntimePlugin`, telemetry) is installed in
/// [`CoreRuntimePack::install_into`] without polluting the plugin list.
const CORE_PLUGINS: &[HostPluginMeta] = &[
    HostPluginMeta {
        id: eliteforge_agent_capability_official_local_first::tools::TOOL_OUTPUT_OFFLOAD_PLUGIN_ID,
        name_key: "agent_runtime.capability.plugin.output_offload",
        description: "Unified file_read entry point, tool output offloading and deferred media hydration",
        provides: &[fw::FILE_READ_CALL_NAME, "ToolOutputOffloadPlugin"],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.tools.discovery",
        name_key: "agent_runtime.capability.plugin.tool_discovery",
        description: "Discover and execute available tools on demand",
        provides: &[
            fw::TOOL_SEARCH_CALL_NAME,
            fw::TOOL_SCHEMA_CALL_NAME,
            fw::TOOL_EXECUTE_CALL_NAME,
        ],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "skills.default",
        name_key: "agent_runtime.capability.plugin.skills",
        description: "Expose skill discovery, loading and resource tools",
        provides: &["SkillsPlugin", "skill_load"],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.continuation-loop",
        name_key: "agent_runtime.capability.plugin.continuation_loop",
        description: "Drive continuation runs within the shared runtime",
        provides: &["ContinuationLoop"],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.summary-loop",
        name_key: "agent_runtime.capability.plugin.summary_loop",
        description: "Drive summary generation runs within the shared runtime",
        provides: &["SummaryLoop"],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.driver.context",
        name_key: "agent_runtime.capability.plugin.default_context",
        description: "Fallback context assembler for driver and minimal runs",
        provides: &["DefaultContextAssembler"],
        provider_id: None,
        required: true,
        fallback_context_assembler: true,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "storage.local",
        name_key: "agent_runtime.capability.plugin.storage_local",
        description: "Local SQLite and filesystem storage",
        provides: &["LocalStoragePlugin"],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.oauth2.default",
        name_key: "agent_runtime.capability.plugin.oauth2",
        description: "Built-in OAuth 2.0 / 2.1 + MCP discovery engine",
        provides: &["Framework OAuth2 default engine"],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
];

const CORE_EXTENSIONS: &[HostExtensionMeta] = &[
    HostExtensionMeta {
        implementation_id: "framework.storage.local",
        raw_extension_point: "framework.conversation-store",
        extension_name: "Storage",
        implementation: "LocalStoragePlugin",
        description: "Local SQLite and filesystem storage",
        description_key: Some("capabilities.extension.storage.local.description"),
        provider: "EliteForge",
        plugin_id: Some("storage.local"),
        required: true,
    },
    HostExtensionMeta {
        implementation_id: "framework.oauth2.default",
        raw_extension_point: "framework.oauth2-engine",
        extension_name: "OAuth 2.1",
        implementation: "Framework OAuth2 default engine",
        description: "Built-in OAuth 2.0 / 2.1 + MCP discovery engine",
        description_key: Some("capabilities.extension.oauth2.default.description"),
        provider: "EliteForge",
        plugin_id: Some("framework.oauth2.default"),
        required: true,
    },
];

#[async_trait]
impl HostCapabilityPack for CoreRuntimePack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: CORE_RUNTIME_PACK_ID,
            name: "Agent Runtime Core",
            description: "Core runtime engine: unified file_read, tool output offloading, tool discovery gateway, skills runtime, loops, OAuth2, and declarative HTTP.",
            name_key: "agent_runtime.capability.pack.core.name",
            description_key: "agent_runtime.capability.pack.core.description",
            readme_key: Some("agent_runtime.capability.pack.core.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-12-25"),
            category: "platform services",
            lifecycle: PackLifecycle::System,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        CORE_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        CORE_EXTENSIONS
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let host = ctx.host;
        let http_declaration_factory = match host.http_variable_provider() {
            Some(provider) => {
                eliteforge_agent_official_plugin_tools_http::HttpDeclarationFactoryPlugin::new()
                    .with_variable_provider(provider)
            }
            None => {
                eliteforge_agent_official_plugin_tools_http::HttpDeclarationFactoryPlugin::new()
            }
        };
        let mut builder = builder
            .plugin(
                host.telemetry()
                    .await
                    .map_err(|_| "telemetry initialization failed")?
                    .plugin()?,
            )
            .capability_skills_root(host.0.path.with_extension("skills"))
            .plugin(
                eliteforge_agent_official_plugin_agui::AgUiPlugin::new(
                    eliteforge_agent_official_plugin_agui::AgUiOptions {
                        capacity: 1024,
                        max_event_bytes: 4 * 1024 * 1024,
                        include_error_details: true,
                        ..Default::default()
                    },
                )
                .map_err(|error| error.to_string())?,
            )
            .plugin(host.storage().await.map_err(|e| e.to_string())?.plugin())
            .plugin(eliteforge_agent_official_plugin_oauth2::OAuth2DefaultPlugin::new())
            .plugin(http_declaration_factory)
            .capability_pack(
                eliteforge_agent_capability_official_local_first::tools::tool_output_offload_pack(
                    Default::default(),
                ),
            )
            .plugin(eliteforge_agent_official_plugin_tools_discovery::ToolDiscoveryPlugin::new())
            .plugin(fw::AgentLoopPlugin::named(
                "tron.continuation-loop",
                eliteforge_agent_framework::ContinuationLoop,
            ))
            .plugin(eliteforge_agent_official_plugin_goal::GoalPlugin)
            .plugin(eliteforge_agent_official_plugin_react::ReactPlugin)
            .plugin(fw::AgentLoopPlugin::named(
                "tron.summary-loop",
                super::super::super::summary_loop::SummaryLoop,
            ))
            .plugin(fw::ContextAssemblerPlugin::named(
                "tron.driver.context",
                fw::DefaultContextAssembler::default(),
            ))
            .plugin(eliteforge_agent_framework::ModelRuntimePlugin::new(
                eliteforge_agent_framework::ModelRuntime::new(
                    eliteforge_agent_framework::ModelRuntimeUpdate::new("", 0, vec![]),
                )
                .map_err(|error| error.to_string())?,
            ));
        if let Some(skills) = host.0.skill_registry.get() {
            builder = builder.plugin(eliteforge_agent_official_plugin_skills::SkillsPlugin::new(
                skills.provider(),
            ));
        }
        Ok(builder)
    }

    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        Ok(vec![
            (
                "framework.tools.discovery".into(),
                eliteforge_agent_official_plugin_tools_discovery::ToolDiscoveryPlugin::new()
                    .catalog_metadata()
                    .unwrap_or_default(),
            ),
            (
                eliteforge_agent_capability_official_local_first::tools::TOOL_OUTPUT_OFFLOAD_PLUGIN_ID
                    .into(),
                eliteforge_agent_capability_official_local_first::tools::ToolOutputOffloadPlugin::catalog_metadata(),
            ),
            (
                "skills.default".into(),
                eliteforge_agent_official_plugin_skills::SkillsPlugin::catalog_metadata(),
            ),
        ])
    }
}
