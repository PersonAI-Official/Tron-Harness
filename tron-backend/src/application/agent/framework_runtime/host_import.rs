//! Validate an imported archive in isolation before touching the installed catalog.
use super::*;

impl FrameworkHost {
    // The caller holds config_lock across this check and the import commit.
    pub(super) fn validate_center_import(
        &self,
        manifest: &serde_json::Value,
        reviewed: &serde_json::Value,
        expected_version: Option<&str>,
    ) -> Result<(), String> {
        if manifest != reviewed {
            return Err("Downloaded manifest differs from the reviewed release".into());
        }
        let parsed: eliteforge_agent_capability_runtime::CapabilityPackManifest =
            serde_json::from_value(manifest.clone()).map_err(|e| e.to_string())?;
        let uninstalled = self.uninstalled_builtin_packs();
        let all = crate::application::agent::query_installed_capability_packs_with_uninstalled(
            &self.0.pack_root,
            "en-US",
            false,
            None,
            &uninstalled,
        )?;
        let current = all.iter().find(|p| p.id == parsed.id);
        if current.map(|p| p.version.as_str()) != expected_version {
            return Err("Installed version changed; refresh before installing".into());
        }
        if current.is_some_and(|p| {
            !crate::application::capability::center::newer(&parsed.version.to_string(), &p.version)
        }) {
            return Err("Only a newer release can replace an installed package".into());
        }
        self.validate_import_dependencies(&parsed)?;
        Ok(())
    }

    /// Reject an import before anything is written to the installed catalog
    /// when a declared dependency is absent or has no compatible version.
    pub(super) fn validate_import_dependencies(
        &self,
        manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest,
    ) -> Result<(), String> {
        if manifest.dependencies.is_empty() {
            return Ok(());
        }
        let uninstalled = self.uninstalled_builtin_packs();
        let all = crate::application::agent::query_installed_capability_packs_with_uninstalled(
            &self.0.pack_root,
            "en-US",
            false,
            None,
            &uninstalled,
        )?;
        for dependency in &manifest.dependencies {
            if !all.iter().any(|p| {
                p.id == dependency.id
                    && semver::Version::parse(&p.version)
                        .is_ok_and(|v| dependency.version.matches(&v))
            }) {
                return Err(format!(
                    "Missing compatible dependency: {} {}",
                    dependency.id, dependency.version
                ));
            }
        }
        Ok(())
    }

    pub(super) async fn validate_pack_import(
        &self,
        bytes: Vec<u8>,
        policy: eliteforge_agent_capability_runtime::InstallPolicy,
        probe_backend: bool,
    ) -> Result<Vec<u8>, String> {
        let host = self.clone();
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            use eliteforge_agent_capability_runtime::CapabilityPackManager;
            let staging = tempfile::tempdir().map_err(|e| e.to_string())?;
            // Validate signed archives against the same host trust store as installation.
            let keys = host.0.pack_root.join("trusted-keys.json");
            if keys.exists() {
                std::fs::copy(keys, staging.path().join("trusted-keys.json"))
                    .map_err(|e| e.to_string())?;
            }
            let manager = CapabilityPackManager::new(staging.path()).map_err(|e| e.to_string())?;
            let installed = manager
                .install_bytes(&bytes, policy)
                .map_err(|e| e.to_string())?;
            let id = &installed.manifest.id;
            let contribution =
                super::host_navigation::read_navigation(&installed.path, &installed.manifest)?;
            if let Some(navigation) = host.0.navigation.get() {
                navigation.validate_pack(id, &contribution)?;
            } else if !contribution.domains.is_empty() || !contribution.menus.is_empty() {
                return Err("navigation service is unavailable".into());
            }
            if let Some(skills) = host.0.skill_registry.get() {
                let roots = installed
                    .manifest
                    .skills
                    .iter()
                    .map(|path| installed.path.join(path))
                    .collect::<Vec<_>>();
                skills
                    .validate_pack_directories(id, &roots)
                    .map_err(|e| e.to_string())?;
            }
            if let (Some(mcp), Some(resources)) =
                (host.0.mcp.get(), host.0.capability_resources.get())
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
                    let owner = resources.resource("mcp", &declaration.id)?;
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
            if let Some(management) = host.0.agent_management.get() {
                let mut catalog = super::host_tool_catalog::ImportedToolCatalog::default();
                catalog.add(&installed.manifest);
                let resources = host.0.capability_resources.get();
                management.validate_tool_catalog_entries(catalog.entries(), |tool| {
                    match tool.source.pack_id.as_deref() {
                        Some(owner) => {
                            FrameworkHost::builtin_pack(owner)
                                || resources.is_some_and(|r| {
                                    r.resource("tool", &tool.tool_code)
                                        .ok()
                                        .flatten()
                                        .is_some_and(|owned| owned.pack_id == owner)
                                })
                        }
                        None => {
                            tool.source.plugin_id.is_some() || tool.source.provider_id.is_some()
                        }
                    }
                })?;
                if let Some(resources) = resources {
                    for (entry, _) in catalog.entries() {
                        let owner = resources.resource("tool", &entry.descriptor.id)?;
                        if owner.as_ref().is_some_and(|owned| &owned.pack_id != id) {
                            return Err(format!(
                                "Tool {} conflicts with another tool",
                                entry.descriptor.id
                            ));
                        }
                    }
                }
            }
            // Validate the native identity/protocol before committing files or
            // disabling an existing version, but never execute untrusted native
            // binaries when importing a disabled pack.
            if probe_backend && installed.manifest.backend.is_some() {
                let (configuration_version, configuration) =
                    host.pack_runtime_configuration(&installed.manifest.id)?;
                let instance = eliteforge_agent_capability_runtime::BackendInstance::new(
                    manager,
                    installed,
                    "tron",
                    configuration_version,
                    configuration,
                )
                .map_err(|e| e.to_string())?;
                runtime.block_on(async {
                    let ready = instance.peer().await.map_err(|e| e.to_string());
                    let shutdown = instance.shutdown().await.map_err(|e| e.to_string());
                    ready?;
                    shutdown
                })?;
            }
            Ok(bytes)
        })
        .await
        .map_err(|e| e.to_string())?
    }
}
