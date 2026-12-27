//! Tron product harness system pack (`tron.harness`).
use super::super::super::{context::TronContext, tools::HarnessTools};
use super::super::{FrameworkHost, connector_tools, host_environment::OptionalToolAudit};
use super::{
    HostCapabilityPack, HostContentMeta, HostExtensionMeta, HostPackBuildContext, HostPackMeta,
    HostPluginMeta, PackLifecycle, SMART_TOOL_POLICY_KEY,
};
use crate::application::agent::tool_catalog::HARNESS_TOOL_PROVIDER_ID;
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use eliteforge_agent_core::ToolProvider;
use eliteforge_agent_framework::FrameworkBuilder;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock, Weak};

const AUDIT_EXTENSION_ID: &str = "tron.tool.audit";
const PACK_EVENTS_EXTENSION_ID: &str = "tron.harness.pack-events";

pub(super) struct TronHarnessPack;

const TRON_HARNESS_PLUGINS: &[HostPluginMeta] = &[
    HostPluginMeta {
        id: "tron.harness.tools",
        name_key: "agent_runtime.capability.plugin.tron_business_tools",
        description: "Provide Tron business tools",
        provides: &["Tron HarnessTools"],
        provider_id: Some(HARNESS_TOOL_PROVIDER_ID),
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.harness.tool-permissions",
        name_key: "agent_runtime.capability.plugin.tron_tool_permissions",
        description: "Apply platform tool permissions and risk approval",
        provides: &["TronToolPolicy"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "framework.context-assembler",
        name_key: "agent_runtime.capability.plugin.context_assembly",
        description: "Assemble bounded context for agent execution",
        provides: &["TronContext + bounded context preparation"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.connector.tools",
        name_key: "agent_runtime.capability.plugin.connector_tools",
        description: "Expose configured connector tools to Agents",
        provides: &["HostConnectorTools"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.harness.tool-authority",
        name_key: "agent_runtime.capability.plugin.tool_authority",
        description: "Enforce tool catalog admission and Agent authorization policy",
        provides: &["ToolCatalogPolicy"],
        provider_id: None,
        required: true,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.harness.audit",
        name_key: "agent_runtime.capability.plugin.tool_audit",
        description: "Record tool invocation audit events when audit logging is enabled",
        provides: &["OptionalToolAudit"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: PACK_EVENTS_EXTENSION_ID,
        name_key: "capability_ui.plugin.pack_events.name",
        description: "Publish capability pack tool and invalidation events to surface subscribers",
        provides: &["PackEventHub"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.artifact-delivery.tool",
        name_key: "agent_runtime.capability.plugin.artifact_delivery",
        description: "Present generated artifacts inside chat responses",
        provides: &["artifacts_present"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.artifact-delivery.guidance",
        name_key: "agent_runtime.capability.plugin.artifact_delivery_guidance",
        description: "Provide artifact delivery guidance to the model context",
        provides: &["ArtifactDeliveryGuidance"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.session-plan.tool",
        name_key: "agent_runtime.capability.plugin.session_plan",
        description: "Save and manage structured session plans",
        provides: &["save_plan"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.office.decoder.docx",
        name_key: "agent_runtime.capability.plugin.office_docx",
        description: "Decode DOCX documents for unified file_read",
        provides: &["DOCX decoder"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
    HostPluginMeta {
        id: "tron.office.decoder.xlsx",
        name_key: "agent_runtime.capability.plugin.office_xlsx",
        description: "Decode XLSX spreadsheets for unified file_read",
        provides: &["XLSX decoder"],
        provider_id: None,
        required: false,
        fallback_context_assembler: false,
        provides_pack_resources_and_skills: false,
    },
];

const TRON_HARNESS_EXTENSIONS: &[HostExtensionMeta] = &[
    HostExtensionMeta {
        implementation_id: "tron.harness.tools",
        raw_extension_point: "framework.tool-provider",
        extension_name: "Tool",
        implementation: "Tron HarnessTools",
        description: "Tron business tool provider",
        description_key: Some("capabilities.extension.tools.harness.description"),
        provider: "Tron",
        plugin_id: Some("tron.harness.tools"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: "tron.harness.tool-permissions",
        raw_extension_point: "framework.tool-policy",
        extension_name: "Tool Policy",
        implementation: "TronToolPolicy",
        description: "Platform tool permissions and risk approval",
        description_key: Some("capabilities.extension.tool_policy.description"),
        provider: "Tron",
        plugin_id: Some("tron.harness.tool-permissions"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: "framework.context-assembler",
        raw_extension_point: "framework.context-assembler",
        extension_name: "Context",
        implementation: "TronContext + bounded context preparation",
        description: "Bounded Tron context preparation",
        description_key: Some("capabilities.extension.context.harness.description"),
        provider: "Tron",
        plugin_id: Some("framework.context-assembler"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: AUDIT_EXTENSION_ID,
        raw_extension_point: "framework.tool-middleware",
        extension_name: "Observe",
        implementation: "ToolAudit middleware",
        description: "Tool audit middleware",
        description_key: Some("capabilities.extension.observe.audit.description"),
        provider: "Tron",
        plugin_id: Some("tron.harness.audit"),
        required: false,
    },
    HostExtensionMeta {
        implementation_id: PACK_EVENTS_EXTENSION_ID,
        raw_extension_point: "framework.tool-middleware",
        extension_name: "Observe",
        implementation: "PackEvent middleware",
        description: "Capability pack event middleware",
        description_key: Some("capability_ui.extension.pack_events.description"),
        provider: "Tron",
        plugin_id: Some("tron.harness.pack-events"),
        required: false,
    },
];

/// Publishes `tool.completed` on the shared [`PackEventHub`] whenever a
/// pack-owned tool completes during an Agent run (success or failure).
struct PackEventMiddleware(super::super::WeakFrameworkHost);

#[async_trait]
impl fw::ToolMiddleware for PackEventMiddleware {
    async fn intercept(
        &self,
        invocation: &fw::ToolInvocationContext<'_>,
        next: fw::ToolNext<'_>,
    ) -> Result<fw::ToolOutput, fw::ToolError> {
        let result = next.run().await;
        let ok = match &result {
            Ok(output) => !output.is_error,
            Err(_) => false,
        };
        if let Some(host) = self.0.upgrade() {
            // The middleware plugin is compiled in unconditionally, while the
            // implementation switch is user-controlled (required: false). Respect
            // the live switch so disabling `tron.harness.pack-events` really stops
            // publishing pack tool events.
            if host.is_implementation_enabled(PACK_EVENTS_EXTENSION_ID) {
                let tool_id = invocation.descriptor.id.as_str();
                let call_name = invocation.descriptor.call_name.as_str();
                if let Some(pack_id) = host.surface_tool_pack(tool_id, call_name) {
                    host.pack_event_hub()
                        .publish_tool_completed(&pack_id, call_name, call_name, ok);
                }
            }
        }
        result
    }
}

#[async_trait]
impl HostCapabilityPack for TronHarnessPack {
    fn meta(&self) -> HostPackMeta {
        HostPackMeta {
            id: tron_harness_capability::PACK_ID,
            name: "Tron Harness",
            description: "Tron context, business tool policy and bundled theme / self-learning skills",
            name_key: "agent_runtime.capability.pack.tron_harness.name",
            description_key: "agent_runtime.capability.pack.tron_harness.description",
            readme_key: Some("agent_runtime.capability.pack.tron_harness.readme"),
            provider: "Tron",
            version: env!("CARGO_PKG_VERSION"),
            updated_at: Some("2026-10-10"),
            category: "development",
            lifecycle: PackLifecycle::System,
        }
    }

    fn plugins(&self) -> &'static [HostPluginMeta] {
        TRON_HARNESS_PLUGINS
    }

    fn extensions(&self) -> &'static [HostExtensionMeta] {
        TRON_HARNESS_EXTENSIONS
    }

    fn extra_contents(&self) -> Vec<HostContentMeta> {
        let mut items: Vec<_> = tron_harness_capability::skill_names()
            .into_iter()
            .map(|name| HostContentMeta::new("Skill", name, ""))
            .collect();
        items.push(HostContentMeta::new(
            "Context",
            "TronContext",
            tron_harness_capability::CONTEXT_IMPLEMENTATION_DESCRIPTION,
        ));
        items.push(HostContentMeta::new(
            "Policy",
            "Tron tool permissions",
            tron_harness_capability::TOOL_IMPLEMENTATION_DESCRIPTION,
        ));
        items
    }

    fn skill_sources(&self) -> Result<Vec<fw::CapabilitySkillSource>, String> {
        let pack =
            tron_harness_capability::TronHarness::new(Arc::new(HarnessTools), []).capability_pack();
        Ok(fw::CapabilityPack::registry_skill_sources(&pack))
    }

    async fn install_into(
        &self,
        mut builder: FrameworkBuilder,
        ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String> {
        let host = ctx.host;
        let harness_pack = tron_harness_capability::TronHarness::new(Arc::new(HarnessTools), [])
            .with_tool_policy(tron_harness_capability::TronToolPolicy(Arc::new(
                super::super::super::tools::PlatformPermissionSource(
                    host.0.agent_management.get().cloned(),
                ),
            )))
            .with_context_preparation(TronContext, 32)
            .capability_pack();
        let delivery_pack = tron_harness_capability::artifact_delivery_pack(
            tron_harness_capability::ArtifactDeliveryConfig::default(),
        );
        let session_plan_pack = tron_harness_capability::session_plan_pack(
            tron_harness_capability::SessionPlanConfig::default(),
        );
        builder = builder
            .capability_pack(harness_pack)
            .capability_pack(delivery_pack)
            .capability_pack(session_plan_pack)
            .plugin(fw::ToolProviderPlugin::new(
                "tron.connector.tools",
                connector_tools::HostConnectorTools(Arc::downgrade(&host.0)),
            ))
            .plugin(fw::ToolPolicyPlugin::new(
                "tron.harness.tool-authority",
                super::super::super::tools::ToolCatalogPolicy::shared(
                    host.0.agent_management.get().cloned(),
                    host.0.skill_registry.get().cloned(),
                    host.weak(),
                ),
            ))
            .plugin(fw::ToolMiddlewarePlugin::new(
                "tron.harness.audit",
                OptionalToolAudit(host.0.observe_enabled.clone()),
            ))
            .plugin(fw::ToolMiddlewarePlugin::new(
                PACK_EVENTS_EXTENSION_ID,
                PackEventMiddleware(host.weak()),
            ));
        for decoder in crate::application::agent::business_tools::office_format_decoders() {
            builder = builder.plugin(decoder);
        }
        Ok(builder)
    }

    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        let delivery_cfg = Arc::new(tron_harness_capability::ArtifactDeliveryConfig::default());
        let plan_cfg = Arc::new(tron_harness_capability::SessionPlanConfig::default());
        Ok(vec![
            (
                "tron.harness.tools".into(),
                cached_harness_catalog_metadata(),
            ),
            (
                "tron.connector.tools".into(),
                connector_tools::HostConnectorTools(Weak::new())
                    .catalog_metadata()
                    .unwrap_or_default(),
            ),
            (
                "tron.artifact-delivery.tool".into(),
                fw::ToolProvider::catalog_metadata(
                    &tron_harness_capability::artifact_delivery::ArtifactToolProvider::new(
                        delivery_cfg,
                    ),
                )
                .unwrap_or_default(),
            ),
            (
                "tron.session-plan.tool".into(),
                fw::ToolProvider::catalog_metadata(
                    &tron_harness_capability::session_plan::SessionPlanToolProvider::new(plan_cfg),
                )
                .unwrap_or_default(),
            ),
        ])
    }

    fn bundled_skills(&self) -> Vec<String> {
        tron_harness_capability::skill_names()
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn config_schema(&self, locale: &str) -> Option<Value> {
        Some(json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                SMART_TOOL_POLICY_KEY: {
                    "type": "boolean",
                    "default": true,
                    "title": tron_i18n::translate(locale, "tron.capability.pack_config.harness.smart_tool_policy.title").into_owned(),
                    "description": tron_i18n::translate(locale, "tron.capability.pack_config.harness.smart_tool_policy.description").into_owned()
                }
            }
        }))
    }

    fn on_extensions_changed(&self, host: &FrameworkHost) {
        host.0.observe_enabled.store(
            host.is_implementation_enabled(AUDIT_EXTENSION_ID),
            std::sync::atomic::Ordering::Release,
        );
    }
}

fn cached_harness_catalog_metadata() -> Vec<fw::ToolCatalogEntry> {
    static CACHE: OnceLock<Vec<fw::ToolCatalogEntry>> = OnceLock::new();
    CACHE
        .get_or_init(|| fw::ToolProvider::catalog_metadata(&HarnessTools).unwrap_or_default())
        .clone()
}
