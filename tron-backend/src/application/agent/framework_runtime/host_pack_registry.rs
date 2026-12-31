//! Single source of truth for compiled-in capability packs.
//!
//! Adding or modifying a host/built-in capability pack happens by implementing
//! [`HostCapabilityPack`] under `host_packs/` and registering one entry in
//! [`host_pack_registry`]. Assembly, cold-start tool discovery, capability
//! center metadata, extension implementations, plugin descriptors, READMEs,
//! configuration schemas, bundled skills, runtime validation, and lifecycle
//! hooks all derive from this registry without outer `if`/`match` branches.
use super::FrameworkHost;
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use eliteforge_agent_framework::FrameworkBuilder;
use eliteforge_agent_plugin_core::ServiceRegistry;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{Arc, OnceLock};

#[path = "host_packs/builtin.rs"]
mod builtin;
#[path = "host_packs/core.rs"]
mod core;
#[path = "host_packs/tron_harness.rs"]
mod tron_harness;

pub const CORE_RUNTIME_PACK_ID: &str = "framework.core";
pub const EXTERNAL_AGENT_PACK_ID: &str = "framework.external-agent";
pub const SMART_TOOL_POLICY_KEY: &str = "smartToolPolicy";

/// Three-tier lifecycle governing whether a pack can be disabled or uninstalled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackLifecycle {
    /// Compiled-in runtime or product kernel. Always active; cannot be disabled or uninstalled.
    System,
    /// Compiled-in optional official extension. Can be enabled/disabled; cannot be uninstalled.
    Builtin,
    /// Dynamically installed on-disk capability pack. Can be enabled/disabled and uninstalled.
    External,
}

impl PackLifecycle {
    pub const fn can_disable(self) -> bool {
        !matches!(self, Self::System)
    }

    pub const fn can_uninstall(self) -> bool {
        matches!(self, Self::External)
    }

    pub const fn is_builtin(self) -> bool {
        !matches!(self, Self::External)
    }
}

/// Static identity and classification metadata owned by a compiled-in pack.
#[derive(Debug, Clone, Copy)]
pub struct HostPackMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub name_key: &'static str,
    pub description_key: &'static str,
    pub readme_key: Option<&'static str>,
    pub provider: &'static str,
    pub version: &'static str,
    pub updated_at: Option<&'static str>,
    pub category: &'static str,
    pub lifecycle: PackLifecycle,
}

/// Declarative metadata for a plugin contributed by a compiled-in pack.
/// Acts as the single source of truth for plugin ownership and capability UI display.
#[derive(Debug, Clone, Copy)]
pub struct HostPluginMeta {
    pub id: &'static str,
    pub name_key: &'static str,
    pub description: &'static str,
    pub provides: &'static [&'static str],
    /// Overrides `ToolSource.provider_id` when different from `id`.
    pub provider_id: Option<&'static str>,
    /// Infrastructure plugin or policy that must stay enabled for every run.
    pub required: bool,
    /// Fallback context assembler used when no higher-priority assembler is active.
    pub fallback_context_assembler: bool,
    /// Attach this pack's `Resource` and `Skill` contents to `provides`.
    pub provides_pack_resources_and_skills: bool,
}

/// Declarative metadata for an extension implementation contributed by a pack.
#[derive(Debug, Clone, Copy)]
pub struct HostExtensionMeta {
    pub implementation_id: &'static str,
    pub raw_extension_point: &'static str,
    pub extension_name: &'static str,
    pub implementation: &'static str,
    pub description: &'static str,
    pub description_key: Option<&'static str>,
    pub provider: &'static str,
    /// Runtime plugin/provider ID backed by this extension implementation, when
    /// it differs from `implementation_id`.
    pub plugin_id: Option<&'static str>,
    /// Non-toggleable system implementation required by the host runtime.
    pub required: bool,
}

/// Static non-tool content entry (skill, context, policy, runtime, resource).
#[derive(Debug, Clone)]
pub struct HostContentMeta {
    pub kind: &'static str,
    pub name: String,
    pub description: &'static str,
}

impl HostContentMeta {
    pub(super) fn new(
        kind: &'static str,
        name: impl Into<String>,
        description: &'static str,
    ) -> Self {
        Self {
            kind,
            name: name.into(),
            description,
        }
    }
}

/// Context passed to [`HostCapabilityPack::install_into`] while building the Framework.
pub(in crate::application::agent::framework_runtime) struct HostPackBuildContext<'a> {
    pub host: &'a FrameworkHost,
}

/// Open-Closed extension contract for compiled-in capability packs.
#[async_trait]
pub(in crate::application::agent::framework_runtime) trait HostCapabilityPack:
    Send + Sync
{
    fn meta(&self) -> HostPackMeta;

    async fn install_into(
        &self,
        builder: FrameworkBuilder,
        ctx: &HostPackBuildContext<'_>,
    ) -> Result<FrameworkBuilder, String>;

    /// Verify that required services for this active pack exist in `registry`.
    fn validate_runtime(&self, _registry: &ServiceRegistry) -> Result<(), String> {
        Ok(())
    }

    /// Declarative metadata for plugins owned by this pack.
    fn plugins(&self) -> &'static [HostPluginMeta] {
        &[]
    }

    /// Declarative metadata for extension implementations owned by this pack.
    fn extensions(&self) -> &'static [HostExtensionMeta] {
        &[]
    }

    /// Static non-tool content entries shown in the capability detail view.
    fn extra_contents(&self) -> Vec<HostContentMeta> {
        Vec::new()
    }

    /// Static `(plugin_id, entries)` tool catalog metadata used for cold-start
    /// discovery without instantiating the full Framework runtime.
    /// Implementations must be purely synchronous and must not call `block_in_place`.
    fn catalog_metadata(&self) -> Result<Vec<(String, Vec<fw::ToolCatalogEntry>)>, String> {
        Ok(Vec::new())
    }

    /// Tool descriptors shown in the capability detail view. Defaults to the
    /// descriptors reported by [`Self::catalog_metadata`].
    fn tool_descriptors(&self) -> Vec<fw::ToolDescriptor> {
        self.catalog_metadata()
            .unwrap_or_default()
            .into_iter()
            .flat_map(|(_, entries)| entries.into_iter().map(|entry| entry.descriptor))
            .collect()
    }

    /// Skill sources projected into the profile skill registry while active.
    fn skill_sources(&self) -> Result<Vec<fw::CapabilitySkillSource>, String> {
        Ok(Vec::new())
    }

    /// Embedded skill names contributed by this pack when active.
    fn bundled_skills(&self) -> Vec<String> {
        Vec::new()
    }

    /// Optional JSON Schema for host-managed pack configuration.
    fn config_schema(&self, _locale: &str) -> Option<Value> {
        None
    }

    /// Optional localized README shown on the capability detail page.
    fn readme(&self, locale: &str) -> Option<String> {
        self.meta()
            .readme_key
            .map(|key| tron_i18n::translate(locale, key).into_owned())
    }

    /// Synchronous hook invoked when extension implementation switches change
    /// (and during host initialization / environment rebuild).
    fn on_extensions_changed(&self, _host: &FrameworkHost) {}

    /// Synchronous hook invoked when the pack's fault-isolation availability changes.
    fn on_availability_changed(&self, _host: &FrameworkHost) {}

    /// Async hook invoked when the pack transitions active state.
    async fn on_state_changed(&self, _host: &FrameworkHost, _active: bool) {}

    /// Async hook invoked after pack configuration is persisted or reset.
    async fn on_configuration_changed(&self, _host: &FrameworkHost) {}
}

/// Process-wide immutable registry of compiled-in capability packs.
pub(in crate::application::agent::framework_runtime) struct HostPackRegistry {
    packs: Vec<Arc<dyn HostCapabilityPack>>,
}

impl HostPackRegistry {
    pub(in crate::application::agent::framework_runtime) fn all(
        &self,
    ) -> &[Arc<dyn HostCapabilityPack>] {
        &self.packs
    }

    pub(in crate::application::agent::framework_runtime) fn get(
        &self,
        id: &str,
    ) -> Option<&Arc<dyn HostCapabilityPack>> {
        self.packs.iter().find(|pack| pack.meta().id == id)
    }

    pub(in crate::application::agent::framework_runtime) fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    pub(in crate::application::agent::framework_runtime) fn lifecycle(
        &self,
        id: &str,
    ) -> PackLifecycle {
        self.get(id)
            .map(|pack| pack.meta().lifecycle)
            .unwrap_or(PackLifecycle::External)
    }

    pub(in crate::application::agent::framework_runtime) fn categories(&self) -> Vec<String> {
        let mut categories = Vec::new();
        for pack in &self.packs {
            let category = pack.meta().category;
            if !categories
                .iter()
                .any(|existing: &String| existing == category)
            {
                categories.push(category.to_owned());
            }
        }
        categories
    }

    /// Map every plugin ID declared by compiled-in packs to its owning pack ID.
    pub(in crate::application::agent::framework_runtime) fn plugin_owner(
        &self,
        plugin_id: &str,
    ) -> Option<&'static str> {
        self.packs.iter().find_map(|pack| {
            pack.plugins()
                .iter()
                .any(|plugin| plugin.id == plugin_id)
                .then_some(pack.meta().id)
        })
    }

    pub(in crate::application::agent::framework_runtime) fn plugin_meta(
        &self,
        plugin_id: &str,
    ) -> Option<&'static HostPluginMeta> {
        self.packs
            .iter()
            .find_map(|pack| pack.plugins().iter().find(|plugin| plugin.id == plugin_id))
    }

    pub(in crate::application::agent::framework_runtime) fn extension_meta(
        &self,
        implementation_id: &str,
    ) -> Option<&'static HostExtensionMeta> {
        self.packs.iter().find_map(|pack| {
            pack.extensions()
                .iter()
                .find(|ext| ext.implementation_id == implementation_id)
        })
    }

    pub(in crate::application::agent::framework_runtime) fn tool_provider_id(
        &self,
        plugin_id: &str,
    ) -> String {
        self.plugin_meta(plugin_id)
            .and_then(|meta| meta.provider_id)
            .unwrap_or(plugin_id)
            .to_owned()
    }

    pub(in crate::application::agent::framework_runtime) fn is_required_plugin(
        &self,
        plugin_id: &str,
    ) -> bool {
        self.plugin_meta(plugin_id)
            .is_some_and(|meta| meta.required)
    }

    pub(in crate::application::agent::framework_runtime) fn is_fallback_context_assembler(
        &self,
        plugin_id: &str,
    ) -> bool {
        self.plugin_meta(plugin_id)
            .is_some_and(|meta| meta.fallback_context_assembler)
    }

    pub(in crate::application::agent::framework_runtime) fn is_required_extension(
        &self,
        implementation_id: &str,
    ) -> bool {
        self.extension_meta(implementation_id)
            .is_some_and(|meta| meta.required)
    }

    /// Resolve the first active, enabled `framework.agent-loop` implementation
    /// contributed by a compiled-in pack for external agent execution.
    pub(in crate::application::agent::framework_runtime) fn enabled_external_loop_id(
        &self,
        pack_enabled: impl Fn(&str) -> bool,
        impl_enabled: impl Fn(&str) -> bool,
    ) -> Option<&'static str> {
        for pack in &self.packs {
            if !pack_enabled(pack.meta().id) {
                continue;
            }
            for ext in pack.extensions() {
                if ext.raw_extension_point == "framework.agent-loop"
                    && impl_enabled(ext.implementation_id)
                {
                    return Some(ext.plugin_id.unwrap_or(ext.implementation_id));
                }
            }
        }
        None
    }

    /// Whether a pack's `framework.skills` extension implementations allow its
    /// skills to be exposed. Packs declaring no `framework.skills` extension
    /// expose their skills whenever the pack itself is active.
    pub(in crate::application::agent::framework_runtime) fn pack_skills_enabled(
        &self,
        pack_id: &str,
        impl_enabled: impl Fn(&str) -> bool,
    ) -> bool {
        let Some(pack) = self.get(pack_id) else {
            return true;
        };
        let mut has_skill_ext = false;
        let mut any_enabled = false;
        for ext in pack.extensions() {
            if ext.raw_extension_point == "framework.skills" {
                has_skill_ext = true;
                if impl_enabled(ext.implementation_id) {
                    any_enabled = true;
                }
            }
        }
        !has_skill_ext || any_enabled
    }

    /// Whether a context contributor provider ID is allowed by its owning pack
    /// and any matching `framework.context-contributor` implementation switch.
    pub(in crate::application::agent::framework_runtime) fn is_context_source_enabled(
        &self,
        provider_id: &str,
        pack_enabled: impl Fn(&str) -> bool,
        impl_enabled: impl Fn(&str) -> bool,
    ) -> bool {
        for pack in &self.packs {
            let mut matched = false;
            let mut any_enabled = false;
            for ext in pack.extensions() {
                if ext.raw_extension_point == "framework.context-contributor"
                    && ext.plugin_id.unwrap_or(ext.implementation_id) == provider_id
                {
                    matched = true;
                    if pack_enabled(pack.meta().id) && impl_enabled(ext.implementation_id) {
                        any_enabled = true;
                    }
                }
            }
            if matched {
                return any_enabled;
            }
        }
        self.plugin_owner(provider_id).is_none_or(pack_enabled)
    }
}

pub(in crate::application::agent::framework_runtime) fn host_pack_registry()
-> &'static HostPackRegistry {
    static REGISTRY: OnceLock<HostPackRegistry> = OnceLock::new();
    REGISTRY.get_or_init(|| HostPackRegistry {
        packs: vec![
            Arc::new(core::CoreRuntimePack),
            Arc::new(tron_harness::TronHarnessPack),
            Arc::new(builtin::LocalFirstPack),
            Arc::new(builtin::MediaHydrationPack),
            Arc::new(builtin::ExternalAgentPack),
            Arc::new(builtin::AgentCollaborationPack),
            Arc::new(builtin::A2uiPack),
            Arc::new(builtin::PersonAiPack),
            Arc::new(builtin::RemoteAccessPack),
            Arc::new(builtin::AutoRoutingPack),
            Arc::new(builtin::DevelopmentPack),
        ],
    })
}

pub(in crate::application::agent::framework_runtime) fn pack_lifecycle(id: &str) -> PackLifecycle {
    host_pack_registry().lifecycle(id)
}
