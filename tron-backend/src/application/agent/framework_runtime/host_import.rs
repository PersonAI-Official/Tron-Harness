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
        let all = crate::application::agent::query_installed_capability_packs(
            &self.0.pack_root,
            "en-US",
            false,
            None,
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
        let all = crate::application::agent::query_installed_capability_packs(
            &self.0.pack_root,
            "en-US",
            false,
            None,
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
            for contribution in super::host_pack_contributions::PACK_CONTRIBUTIONS {
                tracing::trace!(
                    contribution = contribution.name(),
                    "validating capability pack contribution"
                );
                contribution.validate_import(&host, &installed, probe_backend)?;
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
                    // Tier 2b WASM packages have no sidecar process to
                    // handshake with: probe their guest tool provider instead.
                    let ready = if instance.has_wasm_backend() {
                        instance
                            .wasm_list_tools()
                            .await
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    } else {
                        instance.peer().await.map(|_| ()).map_err(|e| e.to_string())
                    };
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
