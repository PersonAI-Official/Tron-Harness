//! Built-in optional extension capability packs (`PackLifecycle::Builtin`).
use super::super::super::tools::LocalScope;
use super::super::{FrameworkHost, builtin_packs};
use super::{
    HostCapabilityPack, HostContentMeta, HostExtensionMeta, HostPackBuildContext, HostPackMeta,
    HostPluginMeta, PackLifecycle,
};
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use eliteforge_agent_core::ToolProvider;
use eliteforge_agent_framework::FrameworkBuilder;
use eliteforge_agent_plugin_core::ServiceRegistry;
use std::sync::Arc;

pub(super) struct LocalFirstPack;

const LOCAL_FIRST_PLUGINS: &[HostPluginMeta] = &[
    HostPluginMeta {
        id: "framework.pty.service",
        name_key: "agent_runtime.capability.plugin.scoped_terminal_service",
        description: "Manage scoped interactive terminal sessions",
        provides: &["PtyService"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.local.scoped.tools",
        name_key: "agent_runtime.capability.plugin.scoped_local_tools",
        description: "Provide filesystem and command tools within the authorized scope",
        provides: &["ScopedLocalToolsPlugin"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.web.tools",
        name_key: "agent_runtime.capability.plugin.web_tools",
        description: "Fetch text from public webpages",
        provides: &["WebToolsPlugin"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.media.decoder.image",
        name_key: "agent_runtime.capability.plugin.media_decoder_image",
        description: "Decode scoped images for unified file_read",
        provides: &["Image decoder"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.media.decoder.pdf",
        name_key: "agent_runtime.capability.plugin.media_decoder_pdf",
        description: "Decode scoped PDF documents for unified file_read",
        provides: &["PDF decoder"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.media.local-resolver",
        name_key: "agent_runtime.capability.plugin.media_local_resolver",
        description: "Resolve scoped local media references before model hydration",
        provides: &["LocalMediaSourceResolver"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
];

const LOCAL_FIRST_EXTENSIONS: &[HostExtensionMeta] = &[
    HostExtensionMeta {
        implementation_id: "framework.local.scoped.tools",
        raw_extension_point: "framework.tool-provider",
        extension_name: "Tool",
        implementation: "ScopedLocalToolsPlugin",
        description: "Scoped local file, command and PTY tools",
        description_key: Some("capabilities.extension.tools.local_scoped.description"),
        provider: "EliteForge",
        plugin_id: Some("framework.local.scoped.tools"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: "framework.web.tools",
        raw_extension_point: "framework.tool-provider",
        extension_name: "Tool",
        implementation: "WebToolsPlugin",
        description: "Public webpage fetching",
        description_key: Some("capabilities.extension.tools.web.description"),
        provider: "EliteForge",
        plugin_id: Some("framework.web.tools"),
        required: false,
    },
];

#[async_trait]
impl HostCapabilityPack for LocalFirstPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: "framework.local-first",
            name: "Local First",
            description: "Scoped local tools, public web fetch and media reading",
            name_key: "agent_runtime.capability.pack.local_first.name",
            description_key: "agent_runtime.capability.pack.local_first.description",
            readme_key: Some("agent_runtime.capability.pack.local_first.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-12-21"),
            category: "tools",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        LOCAL_FIRST_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        LOCAL_FIRST_EXTENSIONS
    }

    fn extra_contents(&self) -> Vec<HostContentMeta> {
        vec![HostContentMeta::new(
            "Resource",
            "PtyService",
            "Shared scoped PTY sessions",
        )]
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack = eliteforge_agent_capability_official_local_first::tools::scoped_local_tools_pack_with_commands(
            Arc::new(LocalScope),
            ctx.host.pty(),
            ctx.host.command_tasks(),
        );
        Ok(builder
            .capability_pack(pack)
            .capability_pack(builtin_packs::web_capability_pack())
            .capability_pack(builtin_packs::media_capability_pack()))
    }

    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        Ok(vec![
            (
                "framework.local.scoped.tools".into(),
                eliteforge_agent_official_plugin_tools_local::local_tool_catalog_metadata(),
            ),
            (
                builtin_packs::WEB_PLUGIN_ID.into(),
                builtin_packs::web_catalog_metadata(),
            ),
        ])
    }
}

pub(super) struct ExternalAgentPack;

const EXTERNAL_AGENT_PLUGINS: &[HostPluginMeta] = &[
    HostPluginMeta {
        id: "framework.external-agent",
        name_key: "agent_runtime.capability.plugin.external_agent",
        description: "Connect external agents to host execution and session bridging",
        provides: &["HostExternalAgent"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.loop",
        name_key: "agent_runtime.capability.plugin.external_agent_loop",
        description: "Run external agents with native session ownership and observation events",
        provides: &["Independent ExternalAgentLoop"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
];

const EXTERNAL_AGENT_EXTENSIONS: &[HostExtensionMeta] = &[
    HostExtensionMeta {
        implementation_id: "framework.external-agent",
        raw_extension_point: "framework.external-agent",
        extension_name: "External Agent",
        implementation: "HostExternalAgent",
        description: "Host adapter for external Agent execution and session bridging",
        description_key: Some("capabilities.extension.external_agent.host.description"),
        provider: "Tron",
        plugin_id: Some("framework.external-agent"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: "framework.loop",
        raw_extension_point: "framework.agent-loop",
        extension_name: "Runtime",
        implementation: "Independent ExternalAgentLoop",
        description: "Independent external execution with native session ownership and observation events",
        description_key: Some("capabilities.extension.external_agent.runtime.description"),
        provider: "EliteForge",
        plugin_id: Some("framework.loop"),
        required: false,
    },
];

#[async_trait]
impl HostCapabilityPack for ExternalAgentPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: "framework.external-agent",
            name: "External Agent",
            description: "External Agent Invocation and Session Bridge",
            name_key: "agent_runtime.capability.pack.external_agent.name",
            description_key: "agent_runtime.capability.pack.external_agent.description",
            readme_key: Some("agent_runtime.capability.pack.external_agent.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-09-27"),
            category: "agent collaboration",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        EXTERNAL_AGENT_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        EXTERNAL_AGENT_EXTENSIONS
    }

    fn extra_contents(&self) -> Vec<HostContentMeta> {
        vec![HostContentMeta::new(
            "Runtime",
            "Independent ExternalAgentLoop",
            "Independent external execution with native session ownership and observation events",
        )]
    }

    fn config_schema(&self, locale: &str) -> Option<serde_json::Value> {
        let defaults = crate::config::SystemAgentConfig::default();
        Some(serde_json::json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "codexCommand": {
                    "type": "string",
                    "default": defaults.codex_command,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.codex_command.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.codex_command.description").into_owned()
                },
                "opencodeCommand": {
                    "type": "string",
                    "default": defaults.opencode_command,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.opencode_command.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.opencode_command.description").into_owned()
                },
                "dshCommand": {
                    "type": "string",
                    "default": defaults.dsh_command,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.dsh_command.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.dsh_command.description").into_owned()
                },
                "agyCommand": {
                    "type": "string",
                    "default": defaults.agy_command,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.agy_command.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.external_agent.agy_command.description").into_owned()
                }
            }
        }))
    }

    async fn on_configuration_changed(&self, host: &FrameworkHost) {
        let Some(management) = host.0.agent_management.get().cloned() else {
            return;
        };
        management.update_system_agents(&host.external_agent_commands());
        if let Err(error) = management.rescan_system_agents().await {
            tracing::warn!(?error, "failed to rescan external agents after configuration change");
        }
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        _ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack = eliteforge_agent_capability_official_local_first::external::external_agent_pack(
            super::super::super::external::HostExternalAgent,
        );
        Ok(builder.capability_pack(pack))
    }
}

pub(super) struct AgentCollaborationPack;

const COLLABORATION_PLUGINS: &[HostPluginMeta] = &[HostPluginMeta {
    id: "tools.agents",
    name_key: "agent_runtime.capability.plugin.agent_collaboration_tools",
    description: "Delegate to child agents and manage independent threads",
    provides: &["AgentToolsPlugin"],
    provider_id: None,
    required: false,
    fallback_context_assembler: false,
    provides_pack_resources_and_skills: false,
}];

const COLLABORATION_EXTENSIONS: &[HostExtensionMeta] = &[HostExtensionMeta {
    implementation_id: "tools.agents",
    raw_extension_point: "framework.tool-provider",
    extension_name: "Tool",
    implementation: "AgentToolsPlugin",
    description: "Child-agent and independent thread tools",
    description_key: Some("capabilities.extension.tools.collaboration.description"),
    provider: "EliteForge",
    plugin_id: Some("tools.agents"),
    required: false,
}];

#[async_trait]
impl HostCapabilityPack for AgentCollaborationPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: eliteforge_agent_capability_official_local_first::tools::AGENT_COLLABORATION_PACK,
            name: "Agent Collaboration",
            description: "Named child-agent delegation and independent threads",
            name_key: "agent_runtime.capability.pack.agent_collaboration.name",
            description_key: "agent_runtime.capability.pack.agent_collaboration.description",
            readme_key: Some("agent_runtime.capability.pack.agent_collaboration.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-10-09"),
            category: "agent collaboration",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        COLLABORATION_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        COLLABORATION_EXTENSIONS
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        _ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack =
            eliteforge_agent_capability_official_local_first::tools::agent_collaboration_pack();
        Ok(builder.capability_pack(pack))
    }

    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        Ok(vec![(
            "tools.agents".into(),
            eliteforge_agent_official_plugin_tools_agents::AgentToolsPlugin::catalog_metadata(),
        )])
    }
}

pub(super) struct A2uiPack;

const A2UI_PLUGINS: &[HostPluginMeta] = &[HostPluginMeta {
    id: "agent.a2ui",
    name_key: "agent_runtime.capability.plugin.a2ui_interfaces",
    description: "Publish interactive interfaces with shared state, guidance and resources",
    provides: &["A2uiService", "A2UI Guidance", "a2ui-interface"],
    provider_id: None,
    required: false,
    fallback_context_assembler: false,
    provides_pack_resources_and_skills: true,
}];

const A2UI_EXTENSIONS: &[HostExtensionMeta] = &[
    HostExtensionMeta {
        implementation_id: "agent.a2ui",
        raw_extension_point: "framework.tool-provider",
        extension_name: "Tool",
        implementation: "A2uiService",
        description: "Publish, expand and manage interactive surfaces",
        description_key: Some("capabilities.extension.tools.a2ui.description"),
        provider: "EliteForge",
        plugin_id: Some("agent.a2ui"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: "agent.a2ui.skills",
        raw_extension_point: "framework.skills",
        extension_name: "Skill",
        implementation: "A2UI Guidance",
        description: "A2UI interface instructions and reference resources",
        description_key: Some("capabilities.extension.skill.a2ui.description"),
        provider: "EliteForge",
        plugin_id: Some("agent.a2ui"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: "agent.a2ui.context",
        raw_extension_point: "framework.context-contributor",
        extension_name: "Context",
        implementation: "A2UI Guidance",
        description: "Negotiated A2UI catalog and usage guidance",
        description_key: Some("capabilities.extension.context.a2ui.description"),
        provider: "EliteForge",
        plugin_id: Some("agent.a2ui"),
        required: false,
    },
];

#[async_trait]
impl HostCapabilityPack for A2uiPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID,
            name: "A2UI Interfaces",
            description: "Optional interactive cards, forms, guidance and skills for A2UI v0.9.1 clients",
            name_key: "agent_runtime.capability.pack.a2ui.name",
            description_key: "agent_runtime.capability.pack.a2ui.description",
            readme_key: Some("agent_runtime.capability.pack.a2ui.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-10-10"),
            category: "development",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        A2UI_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        A2UI_EXTENSIONS
    }

    fn extra_contents(&self) -> Vec<HostContentMeta> {
        vec![
            HostContentMeta::new(
                "Skill",
                eliteforge_agent_official_plugin_a2ui::A2UI_SKILL_NAME,
                "",
            ),
            HostContentMeta::new(
                "Resource",
                "A2uiService",
                "Shared surface state and interaction service",
            ),
            HostContentMeta::new(
                "Resource",
                "references/examples.json",
                "A2UI skill examples",
            ),
            HostContentMeta::new(
                "Resource",
                "catalog.json",
                "Negotiated component catalog index",
            ),
            HostContentMeta::new(
                "Resource",
                "protocol.json",
                "A2UI server-to-client protocol schema",
            ),
            HostContentMeta::new("Resource", "common-types.json", "Shared A2UI schema types"),
            HostContentMeta::new(
                "Resource",
                "components/agent/",
                "Per-component schemas for the negotiated Agent catalog",
            ),
            HostContentMeta::new(
                "Resource",
                "components/minimal/",
                "Per-component schemas for the negotiated minimal catalog",
            ),
        ]
    }

    fn validate_runtime(&self, registry: &ServiceRegistry) -> Result<(), String> {
        if registry
            .get::<eliteforge_agent_official_plugin_a2ui::A2uiService>()
            .is_none()
        {
            return Err(
                "A2UI is not installed in this Framework; restart the profile to enable it".into(),
            );
        }
        Ok(())
    }

    fn skill_sources(&self) -> Result<Vec<fw::CapabilitySkillSource>, String> {
        let pack =
            eliteforge_agent_official_plugin_a2ui::A2uiPack::new().map_err(|e| e.to_string())?;
        Ok(fw::CapabilityPack::registry_skill_sources(&pack))
    }

    fn bundled_skills(&self) -> Vec<String> {
        vec![eliteforge_agent_official_plugin_a2ui::A2UI_SKILL_NAME.to_owned()]
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        _ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack =
            eliteforge_agent_official_plugin_a2ui::A2uiPack::new().map_err(|e| e.to_string())?;
        Ok(builder.capability_pack(pack))
    }

    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        let entries = eliteforge_agent_official_plugin_a2ui::A2uiService::new()
            .map_err(|error| error.to_string())?
            .catalog_metadata()
            .unwrap_or_default();
        Ok(vec![("agent.a2ui".into(), entries)])
    }
}

pub(super) struct PersonAiPack;

const PERSONAI_PLUGINS: &[HostPluginMeta] = &[
    HostPluginMeta {
        id: builtin_packs::PERSONAI_PLUGIN_ID,
        name_key: "agent_runtime.capability.plugin.personai_services",
        description: "Provide account-bound PersonAI tools and quality-aware routing",
        provides: &[
            "PersonAiToolProvider",
            "PersonAiConnection",
            "PersonAiServices",
            "PersonAiModels",
        ],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: builtin_packs::PERSONAI_AUTO_ROUTERS_PLUGIN_ID,
        name_key: "agent_runtime.capability.plugin.personai_services",
        description: "Provide PersonAI quality-tier filtering and routing policies",
        provides: &["PersonAiAutoRouter", "PersonAiTextGenerationAutoRouter"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
];

const PERSONAI_EXTENSIONS: &[HostExtensionMeta] = &[HostExtensionMeta {
    implementation_id: builtin_packs::PERSONAI_PLUGIN_ID,
    raw_extension_point: "framework.tool-provider",
    extension_name: "Tool",
    implementation: "PersonAiToolProvider",
    description: "Account-bound remote tools",
    description_key: Some("capabilities.extension.tools.personai.description"),
    provider: "EliteForge",
    plugin_id: Some(builtin_packs::PERSONAI_PLUGIN_ID),
    required: false,
}];

#[async_trait]
impl HostCapabilityPack for PersonAiPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: builtin_packs::PERSONAI_PACK_ID,
            name: "PersonAI",
            description: "Web search, image generation, task querying and AIGC detection with host credentials",
            name_key: "agent_runtime.capability.pack.personai.name",
            description_key: "agent_runtime.capability.pack.personai.description",
            readme_key: Some("agent_runtime.capability.pack.personai.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-10-10"),
            category: "platform services",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        PERSONAI_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        PERSONAI_EXTENSIONS
    }

    fn extra_contents(&self) -> Vec<HostContentMeta> {
        vec![
            HostContentMeta::new(
                "Resource",
                "PersonAiConnection",
                "Account-bound PersonAI connection",
            ),
            HostContentMeta::new("Resource", "PersonAiServices", "PersonAI API clients"),
            HostContentMeta::new("Resource", "PersonAiModels", "PersonAI model catalog"),
            HostContentMeta::new(
                "Resource",
                "PersonAiAutoRouter",
                "PersonAI quality-aware automatic routing",
            ),
        ]
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack = builtin_packs::personai_capability_pack(Arc::downgrade(&ctx.host.0));
        Ok(builder.capability_pack(pack))
    }

    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        Ok(vec![(
            builtin_packs::PERSONAI_PLUGIN_ID.into(),
            builtin_packs::personai_catalog_metadata(),
        )])
    }

    fn on_availability_changed(&self, host: &FrameworkHost) {
        host.sync_personai_active_flag();
    }

    async fn on_state_changed(&self, host: &FrameworkHost, active: bool) {
        host.sync_personai_active_flag();
        if active {
            if let Some(providers) = host.personai_providers() {
                providers.wake_heartbeat();
            }
        } else {
            let _ = host.close_personai_tools().await;
        }
    }
}

pub(super) struct RemoteAccessPack;

const REMOTE_ACCESS_PLUGINS: &[HostPluginMeta] = &[HostPluginMeta {
    id: eliteforge_agent_capability_official_remote_access::TOOL_PROVIDER_ID,
    name_key: "agent_runtime.capability.plugin.remote_access",
    description: "Manage mobile pairing, access tokens, and remote listener status",
    provides: &["RemoteAccessTools"],
    provider_id: None,
    required: false,
    fallback_context_assembler: false,
    provides_pack_resources_and_skills: false,
}];

const REMOTE_ACCESS_EXTENSIONS: &[HostExtensionMeta] = &[HostExtensionMeta {
    implementation_id: eliteforge_agent_capability_official_remote_access::TOOL_PROVIDER_ID,
    raw_extension_point: "framework.tool-provider",
    extension_name: "Tool",
    implementation: "RemoteAccessTools",
    description: "Mobile pairing, access tokens and remote listener controls",
    description_key: Some("capabilities.extension.tools.remote_access.description"),
    provider: "EliteForge",
    plugin_id: Some(eliteforge_agent_capability_official_remote_access::TOOL_PROVIDER_ID),
    required: false,
}];

#[async_trait]
impl HostCapabilityPack for RemoteAccessPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: eliteforge_agent_capability_official_remote_access::PACK_ID,
            name: "Remote Access",
            description: "Mobile pairing, short-lived access tokens and remote listener management for PersonAI products",
            name_key: "agent_runtime.capability.pack.remote_access.name",
            description_key: "agent_runtime.capability.pack.remote_access.description",
            readme_key: Some("agent_runtime.capability.pack.remote_access.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-11-14"),
            category: "platform services",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        REMOTE_ACCESS_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        REMOTE_ACCESS_EXTENSIONS
    }

    fn extra_contents(&self) -> Vec<HostContentMeta> {
        eliteforge_agent_capability_official_remote_access::skill_names()
            .into_iter()
            .map(|name| HostContentMeta::new("Skill", name, ""))
            .collect()
    }

    fn skill_sources(&self) -> Result<Vec<fw::CapabilitySkillSource>, String> {
        let pack = super::super::super::host_remote_access::capability_pack();
        Ok(fw::CapabilityPack::registry_skill_sources(&pack))
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        _ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack = super::super::super::host_remote_access::capability_pack();
        Ok(builder.capability_pack(pack))
    }

    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        Ok(vec![(
            eliteforge_agent_capability_official_remote_access::TOOL_PROVIDER_ID.into(),
            super::super::super::host_remote_access::catalog_metadata(),
        )])
    }

    async fn on_state_changed(&self, host: &FrameworkHost, _active: bool) {
        if let Some(sync) = host.0.remote_access_sync.get() {
            sync();
        }
    }
}

pub(super) struct AutoRoutingPack;

const AUTO_ROUTING_PLUGINS: &[HostPluginMeta] = &[HostPluginMeta {
    id: "official.plugin.auto-routing",
    name_key: "agent_runtime.capability.plugin.auto_routing",
    description: "Register provider-neutral automatic routing policies",
    provides: &["AutoRoutingPlugin"],
    provider_id: None,
    required: false,
    fallback_context_assembler: false,
    provides_pack_resources_and_skills: false,
}];

#[async_trait]
impl HostCapabilityPack for AutoRoutingPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: "auto-routing",
            name: "Auto Routing",
            description: "Provider-neutral automatic model routing policies",
            name_key: "agent_runtime.capability.pack.auto_routing.name",
            description_key: "agent_runtime.capability.pack.auto_routing.description",
            readme_key: Some("agent_runtime.capability.pack.auto_routing.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-12-21"),
            category: "model routing",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        AUTO_ROUTING_PLUGINS
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        _ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack = eliteforge_agent_capability_official_auto_routing::AutoRoutingCapabilityPack(
            eliteforge_agent_official_plugin_auto_routing::AutoRoutingPlugin::default_routers(),
        );
        Ok(builder.capability_pack(pack))
    }
}

pub(super) struct DevelopmentPack;

const DEVELOPMENT_EXTENSIONS: &[HostExtensionMeta] = &[HostExtensionMeta {
    implementation_id: "framework.development.skills",
    raw_extension_point: "framework.skills",
    extension_name: "Skill",
    implementation: "EliteForge Agent Development Skills",
    description: "Embedded Framework integration, Agent UI integration and UI theme guidance",
    description_key: Some("capabilities.extension.skill.development.description"),
    provider: "EliteForge",
    plugin_id: None,
    required: false,
}];

#[async_trait]
impl HostCapabilityPack for DevelopmentPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: eliteforge_agent_capability_official_development::PACK_ID,
            name: "EliteForge Agent Development",
            description: "Framework and Agent UI development skills, including the Tron capability scaffold generator",
            name_key: "agent_runtime.capability.pack.development.name",
            description_key: "agent_runtime.capability.pack.development.description",
            readme_key: Some("agent_runtime.capability.pack.development.readme"),
            provider: "EliteForge",
            version: eliteforge_agent_capability_official_development::PACK_VERSION,
            updated_at: Some("2026-11-12"),
            category: "development",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        DEVELOPMENT_EXTENSIONS
    }

    fn extra_contents(&self) -> Vec<HostContentMeta> {
        eliteforge_agent_capability_official_development::skill_names()
            .into_iter()
            .map(|name| HostContentMeta::new("Skill", name, ""))
            .collect()
    }

    fn skill_sources(&self) -> Result<Vec<fw::CapabilitySkillSource>, String> {
        let pack = eliteforge_agent_capability_official_development::capability_pack();
        Ok(fw::CapabilityPack::registry_skill_sources(&pack))
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        _ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let pack = eliteforge_agent_capability_official_development::capability_pack();
        Ok(builder.capability_pack(pack))
    }

    fn bundled_skills(&self) -> Vec<String> {
        eliteforge_agent_capability_official_development::skill_names()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }
}

pub(super) const MEDIA_HYDRATION_PACK_ID: &str =
    eliteforge_agent_capability_official_local_first::tools::MEDIA_HYDRATION_PACK;
pub(super) const MEDIA_HYDRATOR_DEFAULT_PLUGIN_ID: &str =
    eliteforge_agent_capability_official_local_first::tools::DEFAULT_MEDIA_HYDRATOR_PLUGIN_ID;

const MEDIA_HYDRATION_PLUGINS: &[HostPluginMeta] = &[HostPluginMeta {
    id: MEDIA_HYDRATOR_DEFAULT_PLUGIN_ID,
    name_key: "agent_runtime.capability.plugin.media_hydrator_default",
    description: "Default image compression, deduplication, and recent-N retention hydrator",
    provides: &["DefaultMediaHydrator"],
    provider_id: None,
    required: false,
    fallback_context_assembler: false,
    provides_pack_resources_and_skills: false,
}];

const MEDIA_HYDRATION_EXTENSIONS: &[HostExtensionMeta] = &[HostExtensionMeta {
    implementation_id: MEDIA_HYDRATOR_DEFAULT_PLUGIN_ID,
    raw_extension_point: fw::MEDIA_HYDRATOR_EXTENSION,
    extension_name: "Media Hydrator",
    implementation: "DefaultMediaHydrator",
    description: "Default replaceable media compression and hydration pipeline",
    description_key: Some("capabilities.extension.media_hydrator.default.description"),
    provider: "EliteForge",
    plugin_id: Some(MEDIA_HYDRATOR_DEFAULT_PLUGIN_ID),
    required: false,
}];

pub(super) struct MediaHydrationPack;

#[async_trait]
impl HostCapabilityPack for MediaHydrationPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: MEDIA_HYDRATION_PACK_ID,
            name: "Media Hydration",
            description: "Default image compression, deduplication, and retention policy for model requests",
            name_key: "agent_runtime.capability.pack.media_hydration.name",
            description_key: "agent_runtime.capability.pack.media_hydration.description",
            readme_key: Some("agent_runtime.capability.pack.media_hydration.readme"),
            provider: "EliteForge",
            version: env!("TRON_FRAMEWORK_VERSION"),
            updated_at: Some("2026-12-29"),
            category: "media",
            lifecycle: PackLifecycle::Builtin,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        MEDIA_HYDRATION_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        MEDIA_HYDRATION_EXTENSIONS
    }

    fn config_schema(&self, locale: &str) -> Option<serde_json::Value> {
        use eliteforge_agent_capability_official_local_first::tools::{
            DEFAULT_MAX_IMAGE_EDGE_PX, DEFAULT_MAX_IMAGE_SIZE_KB, DEFAULT_MAX_RECENT_IMAGES,
        };
        Some(serde_json::json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "maxImageSizeKb": {
                    "type": "integer",
                    "default": DEFAULT_MAX_IMAGE_SIZE_KB,
                    "minimum": 32,
                    "maximum": 4096,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.media_hydration.max_image_size_kb.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.media_hydration.max_image_size_kb.description").into_owned()
                },
                "maxRecentImages": {
                    "type": "integer",
                    "default": DEFAULT_MAX_RECENT_IMAGES,
                    "minimum": 1,
                    "maximum": 100,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.media_hydration.max_recent_images.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.media_hydration.max_recent_images.description").into_owned()
                },
                "maxImageEdgePx": {
                    "type": "integer",
                    "default": DEFAULT_MAX_IMAGE_EDGE_PX,
                    "minimum": 512,
                    "maximum": 4096,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.media_hydration.max_image_edge_px.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.media_hydration.max_image_edge_px.description").into_owned()
                }
            }
        }))
    }

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        if !ctx
            .host
            .is_implementation_enabled(MEDIA_HYDRATOR_DEFAULT_PLUGIN_ID)
        {
            return Ok(builder);
        }
        let host = ctx.host.clone();
        let pack =
            eliteforge_agent_capability_official_local_first::tools::media_hydration_pack_with_provider(
                Arc::new(move || host.media_hydration_config()),
            );
        Ok(builder.capability_pack(pack))
    }
}
