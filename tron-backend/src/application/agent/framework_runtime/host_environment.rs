//! One plugin environment per profile; Agent bindings only select capabilities.
use super::*;
use eliteforge_agent_framework::FrameworkBuilder;

impl FrameworkHost {
    /// Project current capability-pack skills and MCP declarations into the
    /// profile. Packs are authoritative; this runs at startup and after every
    /// install, upgrade or uninstall so stale resources cannot survive.
    pub(super) fn reconcile_capability_resources(&self) -> Result<(), String> {
        use crate::application::capability::CapabilityResource;
        let Some(skills) = self.0.skill_registry.get() else {
            return Ok(());
        };
        let mut sources: Vec<(String, Vec<fw::CapabilitySkillSource>)> = Vec::new();
        if self.is_pack_installed("tron.harness") {
            let harness = tron_harness_capability::TronHarness::new(Arc::new(HarnessTools), [])
                .capability_pack();
            sources.push((
                "tron.harness".into(),
                fw::CapabilityPack::registry_skill_sources(&harness),
            ));
        }
        if self.is_pack_installed(eliteforge_agent_capability_official_remote_access::PACK_ID) {
            let remote_access = super::super::host_remote_access::capability_pack();
            sources.push((
                eliteforge_agent_capability_official_remote_access::PACK_ID.into(),
                fw::CapabilityPack::registry_skill_sources(&remote_access),
            ));
        }
        if self.is_pack_installed(eliteforge_agent_capability_official_development::PACK_ID)
            && self.is_implementation_enabled("framework.development.skills")
        {
            let development = eliteforge_agent_capability_official_development::capability_pack();
            sources.push((
                eliteforge_agent_capability_official_development::PACK_ID.into(),
                fw::CapabilityPack::registry_skill_sources(&development),
            ));
        }
        if self.is_pack_installed("framework.a2ui")
            && self.is_implementation_enabled("agent.a2ui.skills")
        {
            let a2ui = eliteforge_agent_official_plugin_a2ui::A2uiPack::new()
                .map_err(|e| e.to_string())?;
            sources.push((
                "framework.a2ui".into(),
                fw::CapabilityPack::registry_skill_sources(&a2ui),
            ));
        }
        let manager =
            eliteforge_agent_capability_runtime::CapabilityPackManager::new(&self.0.pack_root)
                .map_err(|e| e.to_string())?;
        let installed = manager.installed().map_err(|e| e.to_string())?;
        let mut existing_mcp = self
            .0
            .mcp
            .get()
            .map(|mcp| {
                mcp.list_platform_servers(crate::domain::mcp::PlatformMcpServerListQuery {
                    search: None,
                    status: None,
                })
            })
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or_default()
            .into_iter()
            .map(|server| server.server_code)
            .collect::<std::collections::BTreeSet<_>>();
        let mut mcp_ownership = self
            .0
            .capability_resources
            .get()
            .map(|resources| resources.list())
            .transpose()?
            .unwrap_or_default()
            .into_iter()
            .filter(|resource| resource.kind == "mcp")
            .map(|resource| (resource.code.clone(), resource))
            .collect::<BTreeMap<_, _>>();
        let mut mcp_resources = Vec::new();
        let mut mcp_declarations = Vec::new();
        let mut tool_catalog = super::host_tool_catalog::ImportedToolCatalog::default();
        let mut selected = std::collections::BTreeSet::new();
        for pack in installed.iter().rev() {
            if !selected.insert(pack.manifest.id.clone()) {
                continue;
            }
            tool_catalog.add(&pack.manifest);
            let selection = self.select_installed_pack(&manager, &pack.manifest.id);
            let managed = match selection {
                Ok(managed) => managed,
                Err(error) => {
                    self.record_pack_failure(&pack.manifest.id, error, true);
                    continue;
                }
            };
            let has_skill_implementation = pack
                .manifest
                .implementations
                .iter()
                .any(|implementation| implementation.extension == "framework.skills");
            let skill_implementation_enabled =
                pack.manifest.implementations.iter().any(|implementation| {
                    implementation.extension == "framework.skills"
                        && self.is_implementation_enabled(&implementation.id)
                });
            let skill_sources = if !has_skill_implementation || skill_implementation_enabled {
                fw::CapabilityPack::registry_skill_sources(&managed)
            } else {
                vec![]
            };
            sources.push((pack.manifest.id.clone(), skill_sources));
            if let (Some(_mcp), Some(_resources)) =
                (self.0.mcp.get(), self.0.capability_resources.get())
            {
                let active = self.is_pack_active(&pack.manifest.id);
                for declaration in &pack.manifest.mcp {
                    if existing_mcp.contains(&declaration.id)
                        && !mcp_ownership.contains_key(&declaration.id)
                    {
                        return Err(format!(
                            "MCP {} conflicts with an independent server",
                            declaration.id
                        ));
                    }
                    let mut declaration = declaration.clone();
                    if let eliteforge_agent_capability_runtime::McpDeclarationTransport::Stdio {
                        program,
                        ..
                    } = &mut declaration.transport
                    {
                        *program = pack.path.join(&*program).display().to_string();
                    }
                    mcp_declarations.push((
                        declaration.clone(),
                        active,
                        pack.path.clone(),
                        pack.manifest.id.clone(),
                    ));
                    existing_mcp.insert(declaration.id.clone());
                    let resource = CapabilityResource {
                        pack_id: pack.manifest.id.clone(),
                        kind: "mcp".into(),
                        code: declaration.id.clone(),
                        available: active,
                    };
                    if mcp_ownership
                        .get(&declaration.id)
                        .is_some_and(|owner| owner.pack_id != resource.pack_id)
                    {
                        return Err(format!(
                            "MCP {} conflicts with another capability pack",
                            declaration.id
                        ));
                    }
                    mcp_ownership.insert(declaration.id.clone(), resource.clone());
                    mcp_resources.push(resource);
                }
            }
        }
        // Reuse manifests already verified by startup/install reconciliation.
        // Tool settings must not re-read and hash executable package files.
        {
            let mut metadata = self.0.tool_catalog_metadata.write().unwrap();
            metadata.imported = Some(tool_catalog);
            metadata.initialized = false;
            metadata.generation = metadata.generation.wrapping_add(1);
        }
        // Retire only package-owned MCP entries removed by a new manifest.
        // Native tool packages must not leave a second, obsolete MCP route.
        for resource in mcp_ownership.values().filter(|resource| {
            selected.contains(&resource.pack_id)
                && !mcp_declarations
                    .iter()
                    .any(|(declaration, _, _, _)| declaration.id == resource.code)
        }) {
            if let Some(mcp) = self.0.mcp.get() {
                if existing_mcp.contains(&resource.code) {
                    mcp.delete_platform_server(&resource.code)
                        .map_err(|error| error.to_string())?;
                }
            }
            mcp_resources.push(CapabilityResource {
                available: false,
                ..resource.clone()
            });
        }
        if let Some(mcp) = self.0.mcp.get() {
            mcp.register_pack_contributions(&mcp_declarations)
                .map_err(|e| e.to_string())?;
        }
        if let Some(resources) = self.0.capability_resources.get() {
            resources.register(&mcp_resources)?;
        }
        // Embedded skills live at a stable per-pack path. Rebuilding that path
        // makes the current binary authoritative; installed packages are read
        // directly from their selected version.
        let mut desired = Vec::new();
        let mut embedded_packs = std::collections::BTreeSet::new();
        for (id, items) in sources {
            let active = self.is_pack_active(&id);
            let mut directories = Vec::new();
            for source in items {
                let directory = match source {
                    fw::CapabilitySkillSource::Directory(path) => path,
                    fw::CapabilitySkillSource::Embedded(embedded) => {
                        embedded_packs.insert(pack_cache_component(&id));
                        self.prepare_embedded_skill_root(&id, &embedded)?
                    }
                };
                directories.push(directory);
            }
            desired.push((id, directories, active));
        }
        self.prune_embedded_skill_roots(&embedded_packs)?;
        skills
            .reconcile_pack_directories(&desired)
            .map_err(|e| e.to_string())?;
        skills.rescan_registry().map_err(|e| e.to_string())?;
        if let Some(resources) = self.0.capability_resources.get() {
            let registry_skills = skills
                .list_registry(crate::domain::skill::RegistrySkillListQuery { search: None })
                .map_err(|e| e.to_string())?;
            let skill_owners = registry_skills
                .iter()
                .filter_map(|skill| {
                    skill
                        .provider_pack_id
                        .clone()
                        .map(|pack| (skill.skill_name.clone(), pack))
                })
                .collect::<BTreeMap<_, _>>();
            resources.retain_kind("skill", &skill_owners)?;
            // This reconciliation runs in the background without a request
            // locale; only tool codes are consumed, so use the product default.
            let listing_locale = tron_i18n::DEFAULT_LOCALE.as_str();
            let mut tools = crate::application::agent::BusinessToolCatalog::list_tools(
                None,
                None,
                listing_locale,
            );
            if let Some(management) = self.0.agent_management.get() {
                let mut seen = tools
                    .iter()
                    .map(|tool| tool.tool_code.clone())
                    .collect::<std::collections::HashSet<_>>();
                for tool in management.list_tools(None, None, listing_locale) {
                    if seen.insert(tool.tool_code.clone()) {
                        tools.push(tool);
                    }
                }
            }
            let mut owned = Vec::new();
            let mut uninstalled_tools = std::collections::BTreeSet::new();
            for pack in super::super::capability_catalog::capability_pack_catalog() {
                if !self.is_pack_installed(&pack.id) {
                    for item in pack.contents.iter().filter(|c| c.kind == "Tool") {
                        for tool in tools.iter().filter(|t| t.tool_name == item.name) {
                            uninstalled_tools.insert(("tool".into(), tool.tool_code.clone()));
                        }
                    }
                    continue;
                }
                let available = self.is_pack_active(&pack.id);
                for item in pack.contents.iter().filter(|c| c.kind == "Tool") {
                    if let Some(tool) = tools.iter().find(|t| t.tool_name == item.name) {
                        owned.push(CapabilityResource {
                            pack_id: pack.id.clone(),
                            kind: "tool".into(),
                            code: tool.tool_code.clone(),
                            available,
                        });
                    }
                }
            }
            resources.set_uninstalled(uninstalled_tools);
            for skill in registry_skills {
                if let Some(pack_id) = skill.provider_pack_id {
                    owned.push(CapabilityResource {
                        pack_id,
                        kind: "skill".into(),
                        code: skill.skill_name,
                        available: skill.available,
                    });
                }
            }
            resources.register(&owned)?;
        }
        Ok(())
    }

    /// Materialise embedded skills at a stable per-package path.
    ///
    /// The current binary is authoritative: the previous directory is replaced
    /// only after the new copy is complete, and removed content-hash children
    /// are deleted so no earlier version remains addressable.
    fn prepare_embedded_skill_root(
        &self,
        pack: &str,
        bundle: &fw::EmbeddedCapabilitySkills,
    ) -> Result<PathBuf, String> {
        if bundle.files.is_empty() {
            return Err(format!(
                "capability package `{pack}` has no embedded skills"
            ));
        }
        let root = self
            .0
            .path
            .with_extension("skills-catalog")
            .join(pack_cache_component(pack));
        let destination = root.join("skills");
        let staging = root.join(".skills-next");
        if staging.exists() {
            fs::remove_dir_all(&staging).map_err(|e| e.to_string())?;
        }
        fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        for file in bundle.files {
            let relative = Path::new(file.path);
            if relative.as_os_str().is_empty()
                || relative.is_absolute()
                || relative
                    .components()
                    .any(|component| !matches!(component, std::path::Component::Normal(_)))
            {
                let _ = fs::remove_dir_all(&staging);
                return Err("invalid embedded skill path".into());
            }
            let path = staging.join(relative);
            if let Some(parent) = path.parent() {
                if let Err(error) = fs::create_dir_all(parent) {
                    let _ = fs::remove_dir_all(&staging);
                    return Err(error.to_string());
                }
            }
            if let Err(error) = fs::write(&path, file.contents) {
                let _ = fs::remove_dir_all(&staging);
                return Err(error.to_string());
            }
        }
        let retired = root.join(".skills-old");
        if retired.exists() {
            fs::remove_dir_all(&retired).map_err(|e| e.to_string())?;
        }
        if destination.exists() {
            fs::rename(&destination, &retired).map_err(|e| e.to_string())?;
        }
        if let Err(error) = fs::rename(&staging, &destination) {
            let _ = fs::remove_dir_all(&staging);
            if retired.exists() {
                let _ = fs::rename(&retired, &destination);
            }
            return Err(error.to_string());
        }
        if retired.exists() {
            fs::remove_dir_all(&retired).map_err(|e| e.to_string())?;
        }
        // Older builds addressed embedded skills by content hash; keep only
        // the current directory so removed versions cannot be read.
        for entry in fs::read_dir(&root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            if path != destination {
                if path.is_dir() {
                    fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
                } else {
                    fs::remove_file(&path).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(destination)
    }

    /// Remove skill directories for packages that are no longer embedded.
    fn prune_embedded_skill_roots(
        &self,
        desired: &std::collections::BTreeSet<String>,
    ) -> Result<(), String> {
        let catalog = self.0.path.with_extension("skills-catalog");
        if !catalog.exists() {
            return Ok(());
        }
        for entry in fs::read_dir(&catalog).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                continue;
            }
            if !desired.contains(&entry.file_name().to_string_lossy().to_string()) {
                fs::remove_dir_all(entry.path()).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }

    fn builtin_tool_catalog(
        &self,
        framework: &Framework,
    ) -> Result<Vec<(fw::ToolCatalogEntry, fw::ToolSource)>, String> {
        let services = framework.services().map_err(|e| e.to_string())?;
        let installed = self.0.installed_packs.read().unwrap().clone();
        let packs = super::super::capability_catalog::capability_pack_catalog();
        let mut catalog_entries = Vec::new();
        for (plugin_id, provider) in services
            .providers::<fw::ToolProviderService>()
            .into_iter()
            .zip(services.all::<fw::ToolProviderService>())
        {
            if installed
                .values()
                .any(|ids| ids.iter().any(|id| id == plugin_id))
            {
                continue;
            }
            let Some(entries) = provider.0.catalog_metadata() else {
                continue;
            };
            let pack = packs.iter().find(|pack| {
                pack.contents
                    .iter()
                    .any(|item| item.kind == "Plugin" && item.name == plugin_id)
            });
            let source = fw::ToolSource {
                provider_id: Some(if plugin_id == "tron.harness.tools" {
                    crate::application::agent::tool_catalog::HARNESS_TOOL_PROVIDER_ID.to_owned()
                } else {
                    plugin_id.to_owned()
                }),
                plugin_id: Some(plugin_id.to_owned()),
                pack_id: pack.map(|pack| pack.id.clone()),
                adapter_id: None,
            };
            catalog_entries.extend(entries.into_iter().map(|entry| (entry, source.clone())));
        }
        Ok(catalog_entries)
    }

    async fn discover_imported_tools(
        &self,
        framework: &Framework,
        mut catalog_entries: Vec<(fw::ToolCatalogEntry, fw::ToolSource)>,
    ) -> Result<(), String> {
        if self.0.capability_resources.get().is_none() || self.0.agent_management.get().is_none() {
            return Ok(());
        }
        let services = framework.services().map_err(|e| e.to_string())?;
        let installed = self.0.installed_packs.read().unwrap().clone();
        let options = fw::ModelInvocationOptions::for_call(&fw::RunLimits::default())
            .map_err(|e| e.to_string())?;
        let run = options.run.as_ref().ok_or("catalog context unavailable")?;
        let bundled = crate::application::agent::BusinessToolCatalog::list_tools(
            None,
            None,
            tron_i18n::DEFAULT_LOCALE.as_str(),
        );
        let mut issues = Vec::new();
        let mut ids = catalog_entries
            .iter()
            .map(|(entry, _)| entry.descriptor.id.clone())
            .collect::<std::collections::HashSet<_>>();
        let mut names = catalog_entries
            .iter()
            .map(|(entry, _)| entry.descriptor.call_name.clone())
            .collect::<std::collections::HashSet<_>>();
        for (provider_id, provider) in services
            .providers::<fw::ToolProviderService>()
            .into_iter()
            .zip(services.all::<fw::ToolProviderService>())
        {
            let Some((pack, _)) = installed
                .iter()
                .find(|(_, ids)| ids.iter().any(|id| id == provider_id))
            else {
                continue;
            };
            // Prefer inert metadata: listing settings must not require the
            // credentials, filesystem grants or resources of an Agent run.
            let entries = if let Some(entries) = provider.0.catalog_metadata() {
                entries
                    .into_iter()
                    .map(|entry| (entry, fw::ToolSource::default()))
                    .collect()
            } else {
                let mut lease = match provider.0.lease(run).await {
                    Ok(lease) => lease,
                    Err(error) => {
                        issues.push(crate::domain::agent::ToolCatalogIssue {
                            blocks_tool: true,
                            tool_code: None,
                            tool_name: None,
                            provider_id: Some(provider_id.to_owned()),
                            pack_id: Some(pack.clone()),
                            message: error.to_string(),
                        });
                        continue;
                    }
                };
                let entries = lease
                    .tools
                    .iter()
                    .map(|tool| (tool.catalog_entry(), tool.source.clone()))
                    .collect::<Vec<_>>();
                let report = lease.resources.close_async(Duration::from_secs(5)).await;
                if !report.is_success() {
                    issues.push(crate::domain::agent::ToolCatalogIssue {
                        blocks_tool: false,
                        tool_code: None,
                        tool_name: None,
                        provider_id: Some(provider_id.to_owned()),
                        pack_id: Some(pack.clone()),
                        message: format!("catalog lease cleanup failed: {report:?}"),
                    });
                }
                entries
            };
            for (entry, mut source) in entries {
                if bundled.iter().any(|t| {
                    t.tool_code == entry.descriptor.id || t.tool_name == entry.descriptor.call_name
                }) || ids.contains(&entry.descriptor.id)
                    || names.contains(&entry.descriptor.call_name)
                {
                    issues.push(crate::domain::agent::ToolCatalogIssue {
                        blocks_tool: false,
                        tool_code: Some(entry.descriptor.id.clone()),
                        tool_name: Some(entry.descriptor.call_name.clone()),
                        provider_id: Some(provider_id.to_owned()),
                        pack_id: Some(pack.clone()),
                        message: format!(
                            "Tool {} conflicts with another tool",
                            entry.descriptor.id
                        ),
                    });
                    continue;
                }
                ids.insert(entry.descriptor.id.clone());
                names.insert(entry.descriptor.call_name.clone());
                source
                    .plugin_id
                    .get_or_insert_with(|| provider_id.to_owned());
                source.pack_id.get_or_insert_with(|| pack.clone());
                source
                    .provider_id
                    .get_or_insert_with(|| provider_id.to_owned());
                catalog_entries.push((entry, source));
            }
        }
        self.register_tool_catalog_metadata(
            &catalog_entries,
            issues,
            &installed.into_keys().collect(),
            None,
        )
    }

    pub fn tool_catalog_issues(&self) -> Vec<crate::domain::agent::ToolCatalogIssue> {
        self.0.tool_catalog_issues.read().unwrap().clone()
    }

    pub async fn refresh_capability_catalog(&self) -> Result<(), String> {
        let _guard = self.0.config_lock.lock().await;
        self.ensure_open()?;
        if let Some(framework) = self.0.framework.get() {
            let catalog = self.builtin_tool_catalog(&framework)?;
            self.discover_imported_tools(&framework, catalog).await
        } else {
            self.framework()
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
    }

    pub async fn ensure_capability_catalog(&self) -> Result<(), String> {
        // Metadata has its own generation and publication lock. Waiting for
        // execution admission here would still block settings on a cold Agent.
        self.ensure_open()?;
        self.ensure_tool_metadata().await
    }
    pub(super) async fn framework_builder(
        &self,
        packs: &BTreeMap<String, bool>,
        _implementations: &BTreeMap<String, bool>,
    ) -> Result<FrameworkBuilder, String> {
        let uninstalled = self.0.uninstalled_builtins.read().unwrap().clone();
        let pack_active = |id: &str| {
            !uninstalled.contains(id)
                && packs
                    .get(id)
                    .copied()
                    .unwrap_or_else(|| Self::builtin_pack(id))
                && !self.pack_unavailable(id)
        };
        // Scoped variable provider for declarative `http_tools` and WASM
        // `host.http`: the same implementation is the factory default and is
        // also inserted per-run in `RunContext.extensions` (run-scoped wins).
        let http_declaration_factory =
            match self.http_variable_provider() {
                Some(provider) => {
                    eliteforge_agent_official_plugin_tools_http::HttpDeclarationFactoryPlugin::new()
                        .with_variable_provider(provider)
                }
                None => {
                    eliteforge_agent_official_plugin_tools_http::HttpDeclarationFactoryPlugin::new()
                }
            };
        let mut builder = Framework::builder()
            .plugin(
                self.telemetry()
                    .await
                    .map_err(|_| "telemetry initialization failed")?
                    .plugin()?,
            )
            .capability_skills_root(self.0.path.with_extension("skills"))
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
            .plugin(self.storage().await.map_err(|e| e.to_string())?.plugin())
            // Built-in OAuth 2.0/2.1 default engine (`framework.oauth2.default`):
            // extension point `framework.oauth2-engine`. Capability-pack engines
            // and explicit user selections still take priority in `engine_for`.
            .plugin(eliteforge_agent_official_plugin_oauth2::OAuth2DefaultPlugin::new())
            // Tier 1 declarative HTTP factory: materializes `manifest.http_tools`
            // into host tool bindings with allowed-host / SSRF / credential
            // injection guards.
            .plugin(http_declaration_factory)
            // Always enable automatic tool output offloading (`64 KiB` text, `0` inline Base64 media)
            // plus lazy `MediaHydrator` and `artifact_read` using the host LocalStorage artifact root.
            .capability_pack(
                eliteforge_agent_capability_official_local_first::tools::tool_output_offload_pack(
                    Default::default(),
                ),
            )
            // Stable gateway: every other provider's bindings become wrapped
            // inventory so `request.tools` stays the three base entries plus
            // the run's native whitelist and provider prompt caches survive.
            .plugin(eliteforge_agent_official_plugin_tools_discovery::ToolDiscoveryPlugin::new())
            .plugin(fw::AgentLoopPlugin::named(
                "tron.continuation-loop",
                eliteforge_agent_framework::ContinuationLoop,
            ))
            .plugin(eliteforge_agent_official_plugin_goal::GoalPlugin)
            .plugin(eliteforge_agent_official_plugin_react::ReactPlugin)
            .plugin(fw::AgentLoopPlugin::named(
                "tron.summary-loop",
                super::super::summary_loop::SummaryLoop,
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
            ))
            .plugin(fw::ToolProviderPlugin::new(
                "tron.connector.tools",
                connector_tools::HostConnectorTools(Arc::downgrade(&self.0)),
            ))
            .plugin(fw::ToolPolicyPlugin::new(
                "tron.harness.tool-authority",
                super::super::tools::ToolCatalogPolicy::shared(
                    self.0.agent_management.get().cloned(),
                    self.0.skill_registry.get().cloned(),
                    self.weak(),
                ),
            ))
            .plugin(fw::ToolMiddlewarePlugin::new(
                "tron.harness.audit",
                OptionalToolAudit(self.0.observe_enabled.clone()),
            ));
        let mut installed = BTreeMap::new();
        if pack_active("framework.external-agent") {
            let pack =
                eliteforge_agent_capability_official_local_first::external::external_agent_pack(
                    super::super::external::HostExternalAgent,
                );
            builder = builder.capability_pack(pack);
        }
        if pack_active("framework.local-first") {
            // Local First is one capability pack over the local-first crate: scoped
            // local tools, public web fetch and media readers.
            let pack = eliteforge_agent_capability_official_local_first::tools::scoped_local_tools_pack_with_commands(
                Arc::new(LocalScope),
                self.pty(),
                self.command_tasks(),
            );
            builder = builder
                .capability_pack(pack)
                .capability_pack(builtin_packs::web_capability_pack())
                .capability_pack(builtin_packs::media_capability_pack());
        }
        if pack_active("auto-routing") {
            let pack = eliteforge_agent_capability_official_auto_routing::AutoRoutingCapabilityPack(
                eliteforge_agent_official_plugin_auto_routing::AutoRoutingPlugin::default_routers(),
            );
            builder = builder.capability_pack(pack);
        }
        if pack_active(
            eliteforge_agent_capability_official_local_first::tools::AGENT_COLLABORATION_PACK,
        ) {
            let pack =
                eliteforge_agent_capability_official_local_first::tools::agent_collaboration_pack();
            builder = builder.capability_pack(pack);
        }
        if pack_active(eliteforge_agent_capability_official_development::PACK_ID) {
            let pack = eliteforge_agent_capability_official_development::capability_pack();
            builder = builder.capability_pack(pack);
        }
        if pack_active(eliteforge_agent_capability_official_remote_access::PACK_ID) {
            let pack = super::super::host_remote_access::capability_pack();
            builder = builder.capability_pack(pack);
        }
        if pack_active(tron_harness_capability::PACK_ID) {
            let harness_pack =
                tron_harness_capability::TronHarness::new(Arc::new(HarnessTools), [])
                    .with_tool_policy(tron_harness_capability::TronToolPolicy(Arc::new(
                        super::super::tools::PlatformPermissionSource(
                            self.0.agent_management.get().cloned(),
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
                .capability_pack(session_plan_pack);
        }
        if pack_active(eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID) {
            let pack = eliteforge_agent_official_plugin_a2ui::A2uiPack::new()
                .map_err(|e| e.to_string())?;
            builder = builder.capability_pack(pack);
        }
        if pack_active(builtin_packs::PERSONAI_PACK_ID) {
            let pack = builtin_packs::personai_capability_pack(Arc::downgrade(&self.0));
            builder = builder.capability_pack(pack);
        }
        if let Some(skills) = self.0.skill_registry.get() {
            builder = builder.plugin(eliteforge_agent_official_plugin_skills::SkillsPlugin::new(
                skills.provider(),
            ));
        }
        let manager =
            eliteforge_agent_capability_runtime::CapabilityPackManager::new(&self.0.pack_root)
                .map_err(|error| error.to_string())?;
        let packages = manager
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|p| p.manifest.id)
            .collect::<std::collections::BTreeSet<_>>();
        fn walk_included(
            pack: &Arc<dyn fw::CapabilityPack>,
            visit: &mut impl FnMut(&Arc<dyn fw::CapabilityPack>),
        ) {
            for child in pack.included_packs() {
                visit(&child);
                walk_included(&child, visit);
            }
        }
        fn plugin_ids(pack: &Arc<dyn fw::CapabilityPack>) -> Vec<String> {
            fw::CapabilityPack::plugins(pack.as_ref())
                .iter()
                .map(|p| p.id().to_owned())
                .collect()
        }
        // A managed pack `include`s its resolved dependency graph, so a package
        // that another assembled pack depends on must not also be selected on
        // its own: the Framework rejects a pack that appears twice in the
        // selection closure. Such packages still load (through their dependent)
        // and keep their plugin mapping below.
        //
        // Phase 1 selects every active package. Only dependencies of packages
        // that actually assemble are covered in phase 2, so a dependency whose
        // only consumer failed to assemble is still loaded on its own.
        let mut roots: Vec<(
            String,
            Arc<dyn fw::CapabilityPack>,
            std::collections::BTreeSet<String>,
        )> = Vec::new();
        for package in &packages {
            if Self::builtin_pack(package)
                || self.pack_unavailable(package)
                || !pack_active(package)
            {
                continue;
            }
            let candidate = (|| -> Result<_, String> {
                // Contribution switches are applied per package inside the
                // selection, including the included dependency graph, and the
                // runtime build suppresses backend skill sources so the root
                // needs no second pass here.
                self.select_installed_pack_for_runtime(&manager, package)
            })();
            let managed = match candidate {
                Ok(managed) => managed,
                Err(error) => {
                    self.record_pack_failure(package, error, true);
                    continue;
                }
            };
            let managed: Arc<dyn fw::CapabilityPack> = Arc::new(managed);
            let mut included_ids = std::collections::BTreeSet::new();
            walk_included(&managed, &mut |child| {
                included_ids.insert(child.id().to_owned());
            });
            roots.push((package.clone(), managed, included_ids));
        }
        // Phase 2: a package covered by an assembled root enters only through
        // that root; every other root is selected explicitly. The first pack to
        // register a child owns its plugin mapping.
        let covered = roots
            .iter()
            .flat_map(|(_, _, included_ids)| included_ids.iter().cloned())
            .collect::<std::collections::BTreeSet<_>>();
        for (package, managed, _) in roots {
            if covered.contains(&package) {
                continue;
            }
            installed.insert(package, plugin_ids(&managed));
            walk_included(&managed, &mut |child| {
                installed
                    .entry(child.id().to_owned())
                    .or_insert_with(|| plugin_ids(child));
            });
            builder = builder.capability_pack_arc(managed);
        }
        *self.0.installed_packs.write().unwrap() = installed;
        Ok(builder)
    }
    pub(in crate::application::agent::framework_runtime) fn builtin_pack(id: &str) -> bool {
        matches!(
            id,
            "framework.external-agent"
                | "framework.remote-access"
                | "framework.a2ui"
                | "framework.local-first"
                | "framework.tool-pack.agent-collaboration"
                | "framework.personai"
                | "framework.tools.discovery"
                | "tron.harness"
                | "auto-routing"
                | eliteforge_agent_capability_official_development::PACK_ID
        )
    }
    pub(super) fn main_selection(
        &self,
        framework: &Framework,
        packs: &BTreeMap<String, bool>,
        implementations: &BTreeMap<String, bool>,
        selected_implementations: &BTreeMap<String, String>,
    ) -> Result<AgentSelection, String> {
        let registry = framework.services().map_err(|e| e.to_string())?;
        let impl_enabled = |id: &str| implementations.get(id).copied().unwrap_or(true);
        let uninstalled = self.0.uninstalled_builtins.read().unwrap().clone();
        let pack_enabled = |id: &str| {
            !uninstalled.contains(id)
                && packs
                    .get(id)
                    .copied()
                    .unwrap_or_else(|| Self::builtin_pack(id))
                && !self.pack_unavailable(id)
        };
        if pack_enabled(eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID)
            && registry
                .get::<eliteforge_agent_official_plugin_a2ui::A2uiService>()
                .is_none()
        {
            return Err(
                "A2UI is not installed in this Framework; restart the profile to enable it".into(),
            );
        }
        let installed = self.0.installed_packs.read().unwrap();
        for (id, active) in packs {
            if *active
                && !Self::builtin_pack(id)
                && !uninstalled.contains(id)
                && !self.pack_unavailable(id)
                && !installed.contains_key(id)
            {
                return Err(format!(
                    "capability package {id} is not installed in this Framework; restart the profile to install it"
                ));
            }
        }
        let selected = |id: &str| {
            !installed
                .iter()
                .any(|(pack, providers)| !pack_enabled(pack) && providers.iter().any(|p| p == id))
        };
        let one = |ids: Vec<&str>| -> Result<Option<String>, String> {
            let ids: Vec<_> = ids.into_iter().filter(|id| selected(id)).collect();
            match ids.as_slice() {
                [] => Ok(None),
                [id] => Ok(Some((*id).into())),
                _ => Err(format!(
                    "main Agent requires an explicit capability choice: {ids:?}"
                )),
            }
        };
        Ok(AgentSelection {
            agent_loop: Some("official.loop.react".into()),
            external_agent: registry
                .providers::<fw::ExternalAgentService>()
                .into_iter()
                .next()
                .map(str::to_owned),
            model_strategy: match selected_implementations.get("model") {
                Some(selected)
                    if registry
                        .providers::<fw::ModelStrategyService>()
                        .contains(&selected.as_str()) =>
                {
                    Some(selected.clone())
                }
                _ => one(registry.providers::<fw::ModelStrategyService>())?,
            },
            context_assembler: Some(
                if pack_enabled("tron.harness") && impl_enabled("framework.context-assembler") {
                    "framework.context-assembler"
                } else {
                    "tron.driver.context"
                }
                .into(),
            ),
            tool_providers: Some(
                registry
                    .providers::<fw::ToolProviderService>()
                    .into_iter()
                    .filter(|id| {
                        // Gateway and output offload are host infrastructure and stay ready.
                        if *id
                            == "framework.tools.discovery"
                            || *id
                                == eliteforge_agent_capability_official_local_first::tools::TOOL_OUTPUT_OFFLOAD_PLUGIN_ID
                        {
                            return true;
                        }
                        selected(id)
                            && impl_enabled(id)
                            && (*id != "agent.a2ui"
                                || pack_enabled(
                                    eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID,
                                ))
                            && (*id != "tron.harness.tools" || pack_enabled("tron.harness"))
                            && (*id != "tools.agents"
                                || pack_enabled(
                                    eliteforge_agent_capability_official_local_first::tools::AGENT_COLLABORATION_PACK,
                                ))
                            && (*id != "framework.local.scoped.tools"
                                || pack_enabled("framework.local-first"))
                            && (*id != eliteforge_agent_capability_official_remote_access::TOOL_PROVIDER_ID
                                || pack_enabled(
                                    eliteforge_agent_capability_official_remote_access::PACK_ID,
                                ))
                            && (*id != builtin_packs::PERSONAI_PLUGIN_ID
                                || pack_enabled(builtin_packs::PERSONAI_PACK_ID))
                            && (*id != builtin_packs::WEB_PLUGIN_ID
                                || pack_enabled("framework.local-first"))
                            && (*id != builtin_packs::MEDIA_PLUGIN_ID
                                || pack_enabled("framework.local-first"))
                    })
                    .map(str::to_owned)
                    .collect(),
            ),
            tool_policies: Some(
                registry
                    .providers::<fw::ToolPolicyService>()
                    .into_iter()
                    .filter(|id| *id == "tron.harness.tool-authority" || impl_enabled(id))
                    .map(str::to_owned)
                    .collect(),
            ),
            skills_from_host: self.0.skill_registry.get().is_some(),
            skills: if self.0.skill_registry.get().is_some() {
                None
            } else {
                Some(
                    self.0
                        .skills
                        .read()
                        .unwrap()
                        .iter()
                        .filter(|(pack, _)| {
                            pack_enabled(pack)
                                && match pack.as_str() {
                                    eliteforge_agent_capability_official_development::PACK_ID => {
                                        impl_enabled("framework.development.skills")
                                    }
                                    eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID => {
                                        impl_enabled("agent.a2ui.skills")
                                    }
                                    _ => true,
                                }
                        })
                        .flat_map(|(_, names)| names.clone())
                        .chain(
                            (pack_enabled(eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID)
                                && impl_enabled("agent.a2ui.skills"))
                            .then(|| {
                                    eliteforge_agent_official_plugin_a2ui::A2UI_SKILL_NAME
                                        .to_owned()
                                }),
                        )
                        .collect::<std::collections::BTreeSet<_>>()
                        .into_iter()
                        .collect(),
                )
            },
            context_sources: Some(
                registry
                    .providers::<fw::ContextContributorService>()
                    .into_iter()
                    .filter({
                        let mut seen = std::collections::HashSet::new();
                        move |id| seen.insert(*id)
                    })
                    .filter(|id| {
                        selected(id)
                            && (*id != "agent.a2ui"
                                || (pack_enabled(
                                    eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID,
                                ) && impl_enabled("agent.a2ui.context")))
                    })
                    .map(str::to_owned)
                    .collect(),
            ),
            ..AgentSelection::default()
        })
    }
    pub(super) async fn framework(&self) -> Result<Framework, fw::AgentError> {
        self.0
            .framework
            .get_or_try_init(|| self.initialize_framework())
            .await
    }

    pub(crate) async fn context_layout_catalog(
        &self,
    ) -> Result<Vec<super::super::ContextLayoutContributorInfo>, fw::AgentError> {
        Ok(self
            .context_block_catalog()
            .await?
            .into_iter()
            .filter(|source| source.kind == fw::ContextSourceKind::Data)
            .collect())
    }

    pub(crate) async fn context_block_catalog(
        &self,
    ) -> Result<Vec<super::super::ContextLayoutContributorInfo>, fw::AgentError> {
        let framework = self.runtime_framework().await?;
        let services = framework.services()?;
        Ok(services
            .providers::<fw::ContextContributorService>()
            .into_iter()
            .zip(services.all::<fw::ContextContributorService>())
            .map(|(provider_id, service)| {
                let source = &service.0;
                super::super::ContextLayoutContributorInfo {
                    provider_id: provider_id.to_owned(),
                    block_id: source.block_id().to_owned(),
                    metadata: source.resolved_layout_metadata(),
                    kind: source.kind(),
                }
            })
            .collect())
    }

    async fn initialize_framework(&self) -> Result<Framework, fw::AgentError> {
        loop {
            let before = self.blocked_pack_ids();
            match self.initialize_framework_attempt().await {
                Ok(framework) if before != self.blocked_pack_ids() => {
                    // A dependency may have been assembled before its failure was
                    // discovered. Discard that generation and build without it.
                    let _ = framework.close().await;
                }
                Ok(framework) => return Ok(framework),
                Err(error) if self.isolate_plugin_error(&error) => {}
                Err(error) => return Err(error),
            }
        }
    }

    async fn initialize_framework_attempt(&self) -> Result<Framework, fw::AgentError> {
        if let Some(parent) = self.0.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)
                .map_err(|e| fw::AgentError::InvalidConfiguration(e.to_string()))?;
        }
        self.prepare_artifacts()
            .map_err(fw::AgentError::InvalidConfiguration)?;
        let packs = self.capability_packs();
        let implementations = self.implementation_state();
        self.0.observe_enabled.store(
            implementations
                .get("tron.tool.audit")
                .copied()
                .unwrap_or(true),
            std::sync::atomic::Ordering::Release,
        );
        // Discover before opening the Framework so a failed package lookup cannot
        // leave profile storage or plugin shutdown callbacks without an owner.
        let manager =
            eliteforge_agent_capability_runtime::CapabilityPackManager::new(&self.0.pack_root)
                .map_err(|e| fw::AgentError::InvalidConfiguration(e.to_string()))?;
        let mut installed_skills = BTreeMap::new();
        if self.is_pack_active(tron_harness_capability::PACK_ID) {
            installed_skills.insert(
                tron_harness_capability::PACK_ID.to_owned(),
                tron_harness_capability::skill_names()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            );
        }
        if self.is_pack_active(eliteforge_agent_capability_official_development::PACK_ID) {
            installed_skills.insert(
                eliteforge_agent_capability_official_development::PACK_ID.to_owned(),
                eliteforge_agent_capability_official_development::skill_names()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            );
        }
        let packages = manager
            .installed()
            .map_err(|e| fw::AgentError::InvalidConfiguration(e.to_string()))?
            .into_iter()
            .map(|p| p.manifest.id)
            .collect::<std::collections::BTreeSet<_>>();
        for id in &packages {
            if Self::builtin_pack(id) || self.pack_unavailable(id) || !self.is_pack_active(id) {
                continue;
            }
            let discovery = async {
                let pack = self
                    .select_installed_pack(&manager, id)
                    .map_err(fw::AgentError::InvalidConfiguration)?;
                let has_skill_implementation = pack
                    .installed()
                    .manifest
                    .implementations
                    .iter()
                    .any(|implementation| implementation.extension == "framework.skills");
                let skill_implementation_enabled = pack
                    .installed()
                    .manifest
                    .implementations
                    .iter()
                    .any(|implementation| {
                        implementation.extension == "framework.skills"
                            && self.is_implementation_enabled(&implementation.id)
                    });
                if has_skill_implementation && !skill_implementation_enabled {
                    return Ok(std::collections::BTreeSet::new());
                }
                let selected: Arc<dyn fw::CapabilityPack> = Arc::new(pack);
                let sources = fw::selected_capability_skill_sources(&[selected])
                    .map_err(|e| fw::AgentError::InvalidConfiguration(e.to_string()))?;
                let mut names = std::collections::BTreeSet::new();
                for source in sources {
                    if let fw::CapabilitySkillSource::Directory(directory) = source.source {
                        let provider =
                        eliteforge_agent_official_plugin_skills::FileSystemSkillProvider::new(
                            eliteforge_agent_official_plugin_skills::FileSystemSkillsConfig::new()
                                .without_system_directory()
                                .without_local_directory()
                                .with_system_directory(directory),
                        );
                        let catalog = provider.discover().await?;
                        names.extend(catalog.skills.into_iter().map(|s| s.name));
                    }
                }
                Ok::<_, fw::AgentError>(names)
            }
            .await;
            let names = match discovery {
                Ok(names) => names,
                Err(error) => {
                    self.record_pack_failure(id, error.to_string(), true);
                    continue;
                }
            };
            installed_skills.insert(id.clone(), names.into_iter().collect());
        }
        let framework = self
            .framework_builder(&packs, &implementations)
            .await
            .map_err(fw::AgentError::InvalidConfiguration)?
            .build()
            .await?;
        let builtin_catalog = match self.builtin_tool_catalog(&framework) {
            Ok(catalog) => catalog,
            Err(error) => {
                let _ = framework.close().await;
                return Err(fw::AgentError::InvalidConfiguration(error));
            }
        };
        if let Err(error) = self
            .discover_imported_tools(&framework, builtin_catalog)
            .await
        {
            let _ = framework.close().await;
            return Err(fw::AgentError::InvalidConfiguration(error));
        }
        *self.0.skills.write().unwrap() = installed_skills;
        Ok(framework)
    }
}

struct OptionalToolAudit(Arc<std::sync::atomic::AtomicBool>);
#[async_trait::async_trait]
impl fw::ToolMiddleware for OptionalToolAudit {
    async fn intercept(
        &self,
        invocation: &fw::ToolInvocationContext<'_>,
        next: fw::ToolNext<'_>,
    ) -> Result<fw::ToolOutput, fw::ToolError> {
        if self.0.load(std::sync::atomic::Ordering::Acquire) {
            fw::ToolMiddleware::intercept(&ToolAudit, invocation, next).await
        } else {
            next.run().await
        }
    }
}

pub(super) fn pack_cache_component(pack: &str) -> String {
    pack.as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
