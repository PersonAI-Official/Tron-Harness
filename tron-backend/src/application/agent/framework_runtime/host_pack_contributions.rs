//! Host-side contributions whose state follows a capability pack's lifecycle.
//!
//! Install validation, reconciliation and uninstall cleanup all walk the single
//! ordered [`PACK_CONTRIBUTIONS`] table. A new pack-derived concern implements
//! [`PackContribution`] and is appended here, instead of editing every
//! lifecycle flow. Each phase is optional: a contribution only overrides the
//! phases it participates in.

use super::*;

/// Context for the uninstall cleanup phase.
pub(super) struct PackCleanupContext<'a> {
    pub(super) owner_plugins: &'a std::collections::HashSet<String>,
    pub(super) declared_tool_codes: &'a std::collections::HashSet<String>,
    /// True only when every installed version was removed; shared files must
    /// survive while another runtime still holds a version.
    pub(super) all_versions_removed: bool,
}

/// One host subsystem that owns state derived from capability packs.
pub(super) trait PackContribution: Sync {
    /// Stable identifier used in diagnostics.
    fn name(&self) -> &'static str;

    /// Reject an import before it is committed to the installed catalog.
    fn validate_import(
        &self,
        _host: &FrameworkHost,
        _installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        Ok(())
    }

    /// Rebuild derived host state from the verified installed pack set.
    fn reconcile(
        &self,
        _host: &FrameworkHost,
        _installed: &[eliteforge_agent_capability_runtime::InstalledCapabilityPack],
    ) -> Result<(), String> {
        Ok(())
    }

    /// Drop derived state after the pack has been uninstalled.
    fn cleanup(&self, _host: &FrameworkHost, _pack_id: &str, _ctx: &PackCleanupContext<'_>) {}
}

/// Reconcile resource ownership rows (skills, MCP, tools and agent registries).
struct CapabilityResourceContribution;

impl PackContribution for CapabilityResourceContribution {
    fn name(&self) -> &'static str {
        "capability-resources"
    }

    fn reconcile(
        &self,
        host: &FrameworkHost,
        installed: &[eliteforge_agent_capability_runtime::InstalledCapabilityPack],
    ) -> Result<(), String> {
        host.reconcile_capability_resources_ownership(installed)
    }
}

/// Pack-declared platform internal agents (`tron/agents.json`).
struct PackAgentContribution;

impl PackContribution for PackAgentContribution {
    fn name(&self) -> &'static str {
        "pack-agents"
    }

    fn validate_import(
        &self,
        host: &FrameworkHost,
        installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        // Pack-owned internal agents are validated before install commits so
        // a final-code collision rejects the archive instead of leaving a
        // half-reconciled pack.
        super::host_agents::validate_pack_agent_import(
            &installed.path,
            &installed.manifest,
            host.0.agent_management.get(),
            host.0.capability_resources.get(),
        )
    }

    fn reconcile(
        &self,
        host: &FrameworkHost,
        installed: &[eliteforge_agent_capability_runtime::InstalledCapabilityPack],
    ) -> Result<(), String> {
        super::host_agents::reconcile(host, installed)
    }
}

/// Navigation contributions declared by the pack.
struct NavigationContribution;

impl PackContribution for NavigationContribution {
    fn name(&self) -> &'static str {
        "navigation"
    }

    fn validate_import(
        &self,
        host: &FrameworkHost,
        installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        let id = &installed.manifest.id;
        let contribution =
            super::host_navigation::read_navigation(&installed.path, &installed.manifest)?;
        if let Some(navigation) = host.0.navigation.get() {
            navigation.validate_pack(id, &contribution)?;
        } else if !contribution.domains.is_empty() || !contribution.menus.is_empty() {
            return Err("navigation service is unavailable".into());
        }
        Ok(())
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, _ctx: &PackCleanupContext<'_>) {
        if let Some(navigation) = host.0.navigation.get()
            && let Err(error) = navigation.remove_pack(pack_id) {
                tracing::warn!(
                    %error,
                    pack = pack_id,
                    "capability navigation could not be removed"
                );
            }
    }
}

/// Skills projected from pack skill directories.
struct SkillContribution;

impl PackContribution for SkillContribution {
    fn name(&self) -> &'static str {
        "skills"
    }

    fn validate_import(
        &self,
        host: &FrameworkHost,
        installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        if let Some(skills) = host.0.skill_registry.get() {
            let roots = installed
                .manifest
                .skills
                .iter()
                .map(|path| installed.path.join(path))
                .collect::<Vec<_>>();
            skills
                .validate_pack_directories(&installed.manifest.id, &roots)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, _ctx: &PackCleanupContext<'_>) {
        host.0.skills.write().unwrap().remove(pack_id);
    }
}

/// MCP server declarations owned by the pack.
struct McpContribution;

impl PackContribution for McpContribution {
    fn name(&self) -> &'static str {
        "mcp"
    }

    fn validate_import(
        &self,
        host: &FrameworkHost,
        installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        use crate::application::capability::CapabilityResourceKind;

        let id = &installed.manifest.id;
        if let (Some(mcp), Some(resources)) = (host.0.mcp.get(), host.0.capability_resources.get())
        {
            let existing = mcp
                .list_platform_servers(crate::domain::mcp::PlatformMcpServerListQuery {
                    search: None,
                    status: None,
                })
                .map_err(|e| e.to_string())?
                .into_iter()
                .map(|server| server.server_code)
                .collect::<std::collections::BTreeSet<_>>();
            for declaration in &installed.manifest.mcp {
                let owner = resources.resource(CapabilityResourceKind::Mcp, &declaration.id)?;
                if owner.as_ref().is_some_and(|owner| &owner.pack_id != id)
                    || (owner.is_none() && existing.contains(&declaration.id))
                {
                    return Err(format!(
                        "MCP {} conflicts with an existing server",
                        declaration.id
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Tool catalog metadata and pack-owned tool conflicts.
struct ToolCatalogContribution;

impl PackContribution for ToolCatalogContribution {
    fn name(&self) -> &'static str {
        "tool-catalog"
    }

    fn validate_import(
        &self,
        host: &FrameworkHost,
        installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        use crate::application::capability::CapabilityResourceKind;

        let id = &installed.manifest.id;
        if let Some(management) = host.0.agent_management.get() {
            let mut catalog = super::host_tool_catalog::ImportedToolCatalog::default();
            catalog.add(&installed.manifest);
            let resources = host.0.capability_resources.get();
            management.validate_tool_catalog_entries(catalog.entries(), |tool| {
                match tool.source.pack_id.as_deref() {
                    Some(owner) => {
                        FrameworkHost::builtin_pack(owner)
                            || resources.is_some_and(|r| {
                                r.resource(CapabilityResourceKind::Tool, &tool.tool_code)
                                    .ok()
                                    .flatten()
                                    .is_some_and(|owned| owned.pack_id == owner)
                            })
                    }
                    None => tool.source.plugin_id.is_some() || tool.source.provider_id.is_some(),
                }
            })?;
            if let Some(resources) = resources {
                for (entry, _) in catalog.entries() {
                    let owner =
                        resources.resource(CapabilityResourceKind::Tool, &entry.descriptor.id)?;
                    if owner.as_ref().is_some_and(|owned| &owned.pack_id != id) {
                        return Err(format!(
                            "Tool {} conflicts with another tool",
                            entry.descriptor.id
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, _ctx: &PackCleanupContext<'_>) {
        host.0.installed_packs.write().unwrap().remove(pack_id);
        host.0
            .tool_catalog_issues
            .write()
            .unwrap()
            .retain(|issue| issue.pack_id.as_deref() != Some(pack_id));
    }
}

/// Persisted surface host-permission grants.
struct SurfaceGrantsContribution;

impl PackContribution for SurfaceGrantsContribution {
    fn name(&self) -> &'static str {
        "surface-grants"
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, ctx: &PackCleanupContext<'_>) {
        if !ctx.all_versions_removed {
            return;
        }
        if let Some(grants) = host.0.surface_grants.get()
            && let Err(error) = grants.remove(pack_id) {
                tracing::warn!(
                    %error,
                    pack = pack_id,
                    "capability surface grants could not be removed"
                );
            }
    }
}

/// In-process realtime events for a pack's surfaces.
struct PackEventsContribution;

impl PackContribution for PackEventsContribution {
    fn name(&self) -> &'static str {
        "pack-events"
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, ctx: &PackCleanupContext<'_>) {
        if ctx.all_versions_removed {
            // Close the pack's SSE channel so connected surface subscribers end
            // their streams and the channel's memory is reclaimed.
            host.pack_event_hub().remove(pack_id);
        }
    }
}

/// Agent tool bindings that referred to pack-declared tools/plugins.
struct PackToolsContribution;

impl PackContribution for PackToolsContribution {
    fn name(&self) -> &'static str {
        "pack-tools"
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, ctx: &PackCleanupContext<'_>) {
        if let Some(management) = host.0.agent_management.get()
            && let Err(error) =
                management.forget_pack_tools(pack_id, ctx.owner_plugins, ctx.declared_tool_codes)
            {
                tracing::warn!(%error, pack = pack_id, "capability tools could not be pruned");
            }
    }
}

/// Pack files, extracted skill caches and locks.
struct PackArtifactsContribution;

impl PackContribution for PackArtifactsContribution {
    fn name(&self) -> &'static str {
        "pack-artifacts"
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, ctx: &PackCleanupContext<'_>) {
        // Only purge leftovers once no installed version remains; a version that
        // another runtime still holds must keep its files intact.
        if ctx.all_versions_removed {
            host.purge_pack_artifacts(pack_id);
        }
    }
}

/// Pack-declared selectable agent avatars (`tron/avatars.json`).
struct PackAvatarContribution;

impl PackContribution for PackAvatarContribution {
    fn name(&self) -> &'static str {
        "pack-avatars"
    }

    fn validate_import(
        &self,
        _host: &FrameworkHost,
        installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        super::host_avatars::validate_pack_avatar_import(&installed.path, &installed.manifest)
    }

    fn reconcile(
        &self,
        host: &FrameworkHost,
        installed: &[eliteforge_agent_capability_runtime::InstalledCapabilityPack],
    ) -> Result<(), String> {
        super::host_avatars::reconcile(host, installed)
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, _ctx: &PackCleanupContext<'_>) {
        host.0.pack_avatars.remove_pack(pack_id);
    }
}

/// Pack-declared appearance themes (`tron/themes.json`).
struct PackThemeContribution;

impl PackContribution for PackThemeContribution {
    fn name(&self) -> &'static str {
        "pack-themes"
    }

    fn validate_import(
        &self,
        _host: &FrameworkHost,
        installed: &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
        _probe_backend: bool,
    ) -> Result<(), String> {
        super::host_themes::validate_pack_theme_import(&installed.path, &installed.manifest)
    }

    fn reconcile(
        &self,
        host: &FrameworkHost,
        installed: &[eliteforge_agent_capability_runtime::InstalledCapabilityPack],
    ) -> Result<(), String> {
        super::host_themes::reconcile(host, installed)
    }

    fn cleanup(&self, host: &FrameworkHost, pack_id: &str, _ctx: &PackCleanupContext<'_>) {
        host.0.pack_themes.remove_pack(pack_id);
    }
}

/// Ordered pack lifecycle contributions.
///
/// `reconcile` requires resource ownership before pack agents can bind skills;
/// `cleanup` requires artifacts to be dropped last.
pub(super) const PACK_CONTRIBUTIONS: &[&dyn PackContribution] = &[
    &CapabilityResourceContribution,
    &PackAvatarContribution,
    &PackThemeContribution,
    &PackAgentContribution,
    &NavigationContribution,
    &SkillContribution,
    &McpContribution,
    &ToolCatalogContribution,
    &SurfaceGrantsContribution,
    &PackEventsContribution,
    &PackToolsContribution,
    &PackArtifactsContribution,
];
