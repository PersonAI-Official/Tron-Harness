use std::collections::{HashMap, HashSet};

use super::super::system_agent_model_cache::{
    CodexDiskCacheStatus, ConfigIdentityInfo, RefreshTicket, read_codex_disk_cache,
    read_codex_disk_cache_identity, resolve_config_identity,
};
use super::super::system_agent_model_probe::resolve_executable_path;
use super::*;

const CODEX_SQLITE_CACHE_TTL_MS: i64 = 24 * 60 * 60 * 1000;

struct BaseRefreshOutcome {
    refreshed: bool,
    used_cache: bool,
    cache_hit: bool,
    refresh_error: Option<String>,
}

pub(super) fn supported_system_agents_from_config(
    config: &SystemAgentConfig,
) -> Vec<SupportedSystemAgentDefinition> {
    vec![
        SupportedSystemAgentDefinition {
            agent_code: "dsh".into(),
            name: "DeepSeek Harness".into(),
            description: "DeepSeek Harness CLI agent runtime.".into(),
            runtime_type: AgentRuntimeType::DshHeadless,
            command_name: resolve_dsh_command(&config.dsh_command),
        },
        SupportedSystemAgentDefinition {
            agent_code: "codex".into(),
            name: "Codex".into(),
            description: "OpenAI Codex CLI agent runtime.".into(),
            runtime_type: AgentRuntimeType::CodexExec,
            command_name: config.codex_command.clone(),
        },
        SupportedSystemAgentDefinition {
            agent_code: "opencode".into(),
            name: "OpenCode".into(),
            description: "OpenCode CLI agent runtime.".into(),
            runtime_type: AgentRuntimeType::OpenCodeRun,
            command_name: config.opencode_command.clone(),
        },
        SupportedSystemAgentDefinition {
            agent_code: "agy".into(),
            name: "Antigravity".into(),
            description: "Antigravity CLI agent runtime.".into(),
            runtime_type: AgentRuntimeType::AgyHeadless,
            command_name: config.agy_command.clone(),
        },
    ]
    .into_iter()
    .filter(|agent| agent.agent_code != "dsh" || !agent.command_name.trim().is_empty())
    .collect()
}

impl AgentManagementService {
    pub fn list_platform_system_agents(
        &self,
    ) -> Result<Vec<ManagedSystemAgentRecord>, AgentManagementError> {
        let mut entries = self.repository().list_system_agents()?;
        entries.sort_by(|left, right| left.agent_code.cmp(&right.agent_code));
        Ok(entries
            .into_iter()
            .map(|entry| {
                let catalog = self.resolve_entry_model_catalog(&entry);
                managed_system_record(&entry, None, catalog)
            })
            .collect())
    }

    pub(super) fn bootstrap_system_agents(
        &self,
    ) -> Result<SystemAgentSyncResult, AgentManagementError> {
        let supported_agents = self.supported_agents_snapshot();
        let (available_count, unavailable_count) = self.sync_system_agent_availability(false)?;
        for supported in &supported_agents {
            let _ =
                self.resolve_cached_model_catalog(&supported.agent_code, &supported.command_name);
        }
        let records = self.list_platform_system_agents()?;
        Ok(SystemAgentSyncResult {
            scanned_count: supported_agents.len(),
            available_count,
            unavailable_count,
            records,
        })
    }

    pub async fn rescan_system_agents(
        &self,
    ) -> Result<SystemAgentSyncResult, AgentManagementError> {
        let scanned_count = self.supported_agents_snapshot().len();
        let (available_count, unavailable_count) = self.sync_system_agent_availability(true)?;
        let available_agents = self
            .repository()
            .list_system_agents()?
            .into_iter()
            .filter(|entry| entry.base_agent_code.is_none() && entry.available)
            .collect::<Vec<_>>();

        let refreshes = available_agents.into_iter().map(|entry| async move {
            let _ = self
                .refresh_base_agent_models(&entry.agent_code, &entry.command_name, true)
                .await;
        });
        futures_util::future::join_all(refreshes).await;

        let records = self.list_platform_system_agents()?;
        Ok(SystemAgentSyncResult {
            scanned_count,
            available_count,
            unavailable_count,
            records,
        })
    }

    pub async fn refresh_platform_system_agent_models(
        &self,
        agent_code: &str,
        force: bool,
    ) -> Result<RefreshSystemAgentModelsOutcome, AgentManagementError> {
        let entry = self.required_system_agent(agent_code)?;
        if !entry.available || entry.command_name.trim().is_empty() {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        let base_code = entry
            .base_agent_code
            .as_deref()
            .unwrap_or(&entry.agent_code)
            .to_string();
        let command_name = self.command_name_for_base(&base_code, &entry.command_name);
        let outcome = self
            .refresh_base_agent_models(&base_code, &command_name, force)
            .await?;
        let refreshed_entry = self.required_system_agent(agent_code)?;
        let catalog = self.resolve_entry_model_catalog(&refreshed_entry);
        Ok(RefreshSystemAgentModelsOutcome {
            agent: managed_system_record(&refreshed_entry, None, catalog),
            refreshed: outcome.refreshed,
            used_cache: outcome.used_cache,
            cache_hit: outcome.cache_hit,
            refresh_error: outcome.refresh_error,
        })
    }

    pub async fn refresh_workspace_system_agent_models(
        &self,
        workspace_code: &str,
        agent_code: &str,
        force: bool,
    ) -> Result<RefreshSystemAgentModelsOutcome, AgentManagementError> {
        self.active_workspace_detail(workspace_code)?;
        let entry = self.required_system_agent(agent_code)?;
        if !entry.available || entry.command_name.trim().is_empty() {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        if !self.agent_assigned(agent_code, workspace_code)? {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        let base_code = entry
            .base_agent_code
            .as_deref()
            .unwrap_or(&entry.agent_code)
            .to_string();
        let command_name = self.command_name_for_base(&base_code, &entry.command_name);
        let outcome = self
            .refresh_base_agent_models(&base_code, &command_name, force)
            .await?;
        let refreshed_entry = self.required_system_agent(agent_code)?;
        Ok(RefreshSystemAgentModelsOutcome {
            agent: self.workspace_system_agent_record(workspace_code, &refreshed_entry),
            refreshed: outcome.refreshed,
            used_cache: outcome.used_cache,
            cache_hit: outcome.cache_hit,
            refresh_error: outcome.refresh_error,
        })
    }

    fn sync_system_agent_availability(
        &self,
        clear_previous_error: bool,
    ) -> Result<(usize, usize), AgentManagementError> {
        let existing = self
            .repository()
            .list_system_agents()?
            .into_iter()
            .map(|entry| (entry.agent_code.clone(), entry))
            .collect::<HashMap<_, _>>();

        let now = current_timestamp();
        let mut available_count = 0usize;
        let mut unavailable_count = 0usize;
        let mut discovered_agent_codes = HashSet::new();
        let supported_agents = self.supported_agents_snapshot();

        for supported in &supported_agents {
            let existing_entry = existing.get(&supported.agent_code);
            let availability = self.probe.is_available(&supported.command_name);
            let (available, availability_error) = match availability {
                Ok(true) => (true, None),
                Ok(false) => (false, None),
                Err(message) => (false, Some(message)),
            };
            if !available {
                unavailable_count += 1;
                self.clear_cached_model_catalog_for_agent(&supported.agent_code);
                self.repository()
                    .delete_system_agent(&supported.agent_code)?;
                continue;
            }

            available_count += 1;
            discovered_agent_codes.insert(supported.agent_code.clone());
            let last_error = if clear_previous_error {
                availability_error
            } else {
                availability_error
                    .or_else(|| existing_entry.and_then(|entry| entry.last_error.clone()))
            };
            let entry = SystemAgentRegistryEntry {
                fast_mode: existing_entry.is_some_and(|entry| entry.fast_mode),
                reasoning_effort: existing_entry.and_then(|entry| entry.reasoning_effort),
                avatar_id: existing_entry.and_then(|entry| entry.avatar_id.clone()),
                agent_code: supported.agent_code.clone(),
                base_agent_code: None,
                model_id: None,
                name: supported.name.clone(),
                description: existing_entry
                    .map(|entry| entry.description.clone())
                    .unwrap_or_else(|| supported.description.clone()),
                runtime_type: supported.runtime_type,
                command_name: supported.command_name.clone(),
                source: ManagedAgentSource::System,
                enabled: existing_entry.map(|entry| entry.enabled).unwrap_or(true),
                available: true,
                last_scanned_at: Some(now.clone()),
                last_seen_at: Some(now.clone()),
                last_error,
            };
            self.repository().upsert_system_agent(&entry)?;
        }

        let mut repository = self.repository();
        let refreshed = repository
            .list_system_agents()?
            .into_iter()
            .map(|entry| (entry.agent_code.clone(), entry))
            .collect::<HashMap<_, _>>();
        for (agent_code, old_entry) in &existing {
            if let Some(base) = old_entry.base_agent_code.as_deref() {
                let mut entry = old_entry.clone();
                let supported = supported_agents
                    .iter()
                    .find(|agent| agent.agent_code == base);
                let base_entry = refreshed.get(base);
                entry.available = base_entry.is_some_and(|agent| agent.available);
                entry.last_scanned_at = Some(now.clone());
                entry.last_error = base_entry.and_then(|agent| agent.last_error.clone());
                if let Some(supported) = supported {
                    entry.command_name = supported.command_name.clone();
                    entry.runtime_type = supported.runtime_type;
                }
                if entry.available {
                    entry.last_seen_at = Some(now.clone());
                }
                repository.upsert_system_agent(&entry)?;
                continue;
            }
            if !discovered_agent_codes.contains(agent_code) {
                self.clear_cached_model_catalog_for_agent(agent_code);
                repository.delete_system_agent(agent_code)?;
            }
        }
        Ok((available_count, unavailable_count))
    }

    async fn refresh_base_agent_models(
        &self,
        base_code: &str,
        command_name: &str,
        force: bool,
    ) -> Result<BaseRefreshOutcome, AgentManagementError> {
        let identity_info = resolve_config_identity(base_code, command_name);
        let current_cache = self.resolve_cached_model_catalog(base_code, command_name);
        if !force
            && current_cache.model_cache_state == SystemAgentModelCacheState::Ready
            && !current_cache.models.is_empty()
        {
            return Ok(BaseRefreshOutcome {
                refreshed: false,
                used_cache: true,
                cache_hit: true,
                refresh_error: None,
            });
        }

        match self
            .refresh_coordinator
            .acquire(base_code, &identity_info.config_identity)
        {
            RefreshTicket::Follower(mut rx) => {
                let probe_result = loop {
                    if let Some(result) = rx.borrow().clone() {
                        break result;
                    }
                    if rx.changed().await.is_err() {
                        break Err("model refresh channel closed".to_string());
                    }
                };
                let preserved = self.resolve_cached_model_catalog(base_code, command_name);
                match probe_result {
                    Ok(_) => Ok(BaseRefreshOutcome {
                        refreshed: true,
                        used_cache: false,
                        cache_hit: false,
                        refresh_error: None,
                    }),
                    Err(error) => Ok(BaseRefreshOutcome {
                        refreshed: false,
                        used_cache: !preserved.models.is_empty(),
                        cache_hit: false,
                        refresh_error: Some(error),
                    }),
                }
            }
            RefreshTicket::Leader(guard) => {
                let probe = Arc::clone(&self.probe);
                let probe_code = base_code.to_string();
                let probe_cmd = command_name.to_string();
                let probe_result =
                    tokio::task::spawn_blocking(move || probe.list_models(&probe_code, &probe_cmd))
                        .await
                        .map_err(|error| format!("model probe task failed: {error}"))
                        .and_then(|inner| inner);

                match probe_result {
                    Ok(probed) => {
                        let now_ms = chrono::Utc::now().timestamp_millis();
                        let now_ts = crate::shared::time::timestamp_from_millis(now_ms);
                        let external_cache_identity = if base_code == "codex" {
                            read_codex_disk_cache_identity()
                        } else {
                            None
                        };
                        let cache_record = SystemAgentModelCacheRecord {
                            agent_code: base_code.to_string(),
                            config_identity: identity_info.config_identity.clone(),
                            models: probed.models.clone(),
                            cli_version: probed
                                .cli_version
                                .clone()
                                .or(identity_info.static_cli_version.clone()),
                            external_cache_identity,
                            binary_signature: identity_info.binary_signature.clone(),
                            fetched_at: now_ms,
                            updated_at: now_ms,
                        };
                        self.repository()
                            .upsert_system_agent_model_cache(&cache_record)?;
                        self.set_cached_model_catalog_entry(
                            base_code,
                            &identity_info.config_identity,
                            CachedModelCatalogEntry {
                                models: probed.models.clone(),
                                model_cache_state: SystemAgentModelCacheState::Ready,
                                models_updated_at: Some(now_ts.clone()),
                            },
                        );
                        self.record_base_agent_probe_status(base_code, &now_ts, None)?;
                        guard.finish(Ok(probed.models));
                        Ok(BaseRefreshOutcome {
                            refreshed: true,
                            used_cache: false,
                            cache_hit: false,
                            refresh_error: None,
                        })
                    }
                    Err(error) => {
                        let now_ts = current_timestamp();
                        let _ = self.record_base_agent_probe_status(
                            base_code,
                            &now_ts,
                            Some(error.clone()),
                        );
                        let preserved = self.resolve_cached_model_catalog(base_code, command_name);
                        guard.finish(Err(error.clone()));
                        Ok(BaseRefreshOutcome {
                            refreshed: false,
                            used_cache: !preserved.models.is_empty(),
                            cache_hit: false,
                            refresh_error: Some(error),
                        })
                    }
                }
            }
        }
    }

    fn record_base_agent_probe_status(
        &self,
        base_code: &str,
        scanned_at: &str,
        last_error: Option<String>,
    ) -> Result<(), AgentManagementError> {
        let mut repository = self.repository();
        let entries = repository.list_system_agents()?;
        for mut entry in entries {
            let is_target = entry.agent_code == base_code
                || entry.base_agent_code.as_deref() == Some(base_code);
            if !is_target {
                continue;
            }
            entry.last_scanned_at = Some(scanned_at.to_string());
            if last_error.is_none() {
                entry.last_seen_at = Some(scanned_at.to_string());
            }
            entry.last_error = last_error.clone();
            repository.upsert_system_agent(&entry)?;
        }
        Ok(())
    }

    fn command_name_for_base(&self, base_code: &str, fallback: &str) -> String {
        self.supported_agents_snapshot()
            .into_iter()
            .find(|agent| agent.agent_code == base_code)
            .map(|agent| agent.command_name)
            .filter(|cmd| !cmd.trim().is_empty())
            .unwrap_or_else(|| fallback.to_string())
    }

    pub(super) fn resolve_entry_model_catalog(
        &self,
        entry: &SystemAgentRegistryEntry,
    ) -> CachedModelCatalogEntry {
        let base_code = entry
            .base_agent_code
            .as_deref()
            .unwrap_or(&entry.agent_code);
        let command_name = self.command_name_for_base(base_code, &entry.command_name);
        self.resolve_cached_model_catalog(base_code, &command_name)
    }

    pub(super) fn system_agent_models_for_base(
        &self,
        base_code: &str,
    ) -> Vec<SystemAgentModelRecord> {
        let command_name = self.command_name_for_base(base_code, base_code);
        self.resolve_cached_model_catalog(base_code, &command_name)
            .models
    }

    fn resolve_cached_model_catalog(
        &self,
        base_code: &str,
        command_name: &str,
    ) -> CachedModelCatalogEntry {
        let normalized_code = base_code.trim().to_ascii_lowercase();
        let identity_info = resolve_config_identity(&normalized_code, command_name);
        if normalized_code == "codex" {
            return self.resolve_codex_model_catalog(&identity_info);
        }

        if let Some(entry) =
            self.cached_model_catalog_entry(&normalized_code, &identity_info.config_identity)
        {
            return entry;
        }

        let db_cache = self
            .repository()
            .get_system_agent_model_cache(&normalized_code, &identity_info.config_identity)
            .ok()
            .flatten();
        if let Some(cache) = db_cache {
            let catalog_entry = CachedModelCatalogEntry {
                models: cache.models,
                model_cache_state: SystemAgentModelCacheState::Ready,
                models_updated_at: Some(crate::shared::time::timestamp_from_millis(
                    cache.fetched_at,
                )),
            };
            self.set_cached_model_catalog_entry(
                &normalized_code,
                &identity_info.config_identity,
                catalog_entry.clone(),
            );
            return catalog_entry;
        }

        CachedModelCatalogEntry {
            models: Vec::new(),
            model_cache_state: SystemAgentModelCacheState::Missing,
            models_updated_at: None,
        }
    }

    fn resolve_codex_model_catalog(
        &self,
        identity_info: &ConfigIdentityInfo,
    ) -> CachedModelCatalogEntry {
        let (recorded_cli_version, db_cache) = {
            let mut repo = self.repository();
            let cli_version = identity_info.binary_signature.as_deref().and_then(|sig| {
                repo.find_system_agent_cli_version_by_signature("codex", sig)
                    .ok()
                    .flatten()
            });
            let db_cache = repo
                .get_system_agent_model_cache("codex", &identity_info.config_identity)
                .ok()
                .flatten();
            (cli_version, db_cache)
        };

        let recorded_external_identity = db_cache
            .as_ref()
            .and_then(|cache| cache.external_cache_identity.as_deref());
        let disk_status = read_codex_disk_cache(
            identity_info,
            recorded_cli_version.as_deref(),
            recorded_external_identity,
            |external_id| {
                self.repository()
                    .find_system_agent_config_by_external_identity("codex", external_id)
                    .ok()
                    .flatten()
            },
        );
        if let CodexDiskCacheStatus::Hit(hit) = disk_status {
            let entry = CachedModelCatalogEntry {
                models: hit.models,
                model_cache_state: SystemAgentModelCacheState::Ready,
                models_updated_at: Some(crate::shared::time::timestamp_from_millis(
                    hit.fetched_at_ms,
                )),
            };
            self.set_cached_model_catalog_entry(
                "codex",
                &identity_info.config_identity,
                entry.clone(),
            );
            return entry;
        }

        if let Some(cache) = db_cache {
            let now_ms = chrono::Utc::now().timestamp_millis();
            let same_binary = identity_info.binary_signature.is_none()
                || cache.binary_signature == identity_info.binary_signature;
            let fresh = now_ms.saturating_sub(cache.fetched_at) <= CODEX_SQLITE_CACHE_TTL_MS;
            let state = if same_binary && fresh && !cache.models.is_empty() {
                SystemAgentModelCacheState::Ready
            } else {
                SystemAgentModelCacheState::Stale
            };
            let entry = CachedModelCatalogEntry {
                models: cache.models,
                model_cache_state: state,
                models_updated_at: Some(crate::shared::time::timestamp_from_millis(
                    cache.fetched_at,
                )),
            };
            self.set_cached_model_catalog_entry(
                "codex",
                &identity_info.config_identity,
                entry.clone(),
            );
            return entry;
        }

        if let Some(entry) =
            self.cached_model_catalog_entry("codex", &identity_info.config_identity)
        {
            return entry;
        }

        CachedModelCatalogEntry {
            models: Vec::new(),
            model_cache_state: SystemAgentModelCacheState::Missing,
            models_updated_at: None,
        }
    }

    pub fn list_runtime_capabilities(
        &self,
    ) -> Result<Vec<RuntimeAdapterCapabilityRecord>, AgentManagementError> {
        let entries = self.repository().list_system_agents()?;
        Ok(build_runtime_capabilities(&entries))
    }

    pub fn runtime_capability(
        &self,
        adapter_key: &str,
    ) -> Result<Option<RuntimeAdapterCapabilityRecord>, AgentManagementError> {
        let entries = self.repository().list_system_agents()?;
        Ok(find_runtime_capability(&entries, adapter_key))
    }

    pub fn enable_platform_system_agent(
        &self,
        agent_code: &str,
    ) -> Result<ManagedSystemAgentRecord, AgentManagementError> {
        let mut entry = self.required_system_agent(agent_code)?;
        if !entry.available {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        entry.enabled = true;
        self.repository().upsert_system_agent(&entry)?;
        let catalog = self.resolve_entry_model_catalog(&entry);
        Ok(managed_system_record(&entry, None, catalog))
    }

    pub fn disable_platform_system_agent(
        &self,
        agent_code: &str,
    ) -> Result<ManagedSystemAgentRecord, AgentManagementError> {
        let mut entry = self.required_system_agent(agent_code)?;
        if !entry.available {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        entry.enabled = false;
        self.repository().upsert_system_agent(&entry)?;
        let catalog = self.resolve_entry_model_catalog(&entry);
        Ok(managed_system_record(&entry, None, catalog))
    }

    pub fn list_workspace_system_agents(
        &self,
        workspace_code: &str,
    ) -> Result<Vec<ManagedSystemAgentRecord>, AgentManagementError> {
        self.active_workspace_detail(workspace_code)?;
        let policies = self
            .repository()
            .list_workspace_system_policies(Some(workspace_code))?
            .into_iter()
            .map(|policy| (policy.agent_code.clone(), policy))
            .collect::<HashMap<_, _>>();
        let entries = self.repository().list_system_agents()?;
        let codes = entries
            .iter()
            .map(|entry| entry.agent_code.clone())
            .collect::<Vec<_>>();
        let allowed = self.assigned_agent_codes(workspace_code, &codes)?;
        let mut assigned = Vec::new();
        for entry in entries {
            if allowed.contains(&entry.agent_code) {
                assigned.push(entry);
            }
        }
        let mut entries = assigned;
        entries.sort_by(|left, right| left.agent_code.cmp(&right.agent_code));
        Ok(entries
            .into_iter()
            .map(|entry| {
                let disabled = policies
                    .get(entry.agent_code.as_str())
                    .is_some_and(|policy| !policy.enabled);
                let catalog = self.resolve_entry_model_catalog(&entry);
                managed_system_record(&entry, Some(disabled), catalog)
            })
            .collect())
    }

    pub fn resolve_workspace_agent_runtime(
        &self,
        workspace_code: &str,
        requested_agent_code: Option<&str>,
    ) -> Result<ResolvedAgentRuntime, AgentManagementError> {
        self.active_workspace_detail(workspace_code)?;
        let normalized_agent_code = requested_agent_code
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(MAIN_AGENT_CODE);
        if normalized_agent_code.is_empty() {
            return Err(AgentManagementError::SystemAgentNotFound);
        }
        if let Some(definition) =
            self.resolve_internal_agent_default(workspace_code, normalized_agent_code)?
        {
            if !definition.enabled {
                return Err(AgentManagementError::SystemAgentUnavailable);
            }
            return Ok(ResolvedAgentRuntime {
                system_fast_mode: false,
                system_reasoning_effort: None,
                agent_code: definition.agent_code,
                system_model_id: None,
                runtime_type: AgentRuntimeType::React,
                command_name: None,
                name: definition.name,
            });
        }
        if !self.agent_assigned(normalized_agent_code, workspace_code)? {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        let entry = self.required_system_agent(normalized_agent_code)?;
        if !entry.available || !entry.enabled || entry.command_name.trim().is_empty() {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        let workspace_override_disabled = self
            .repository()
            .list_workspace_system_policies(Some(workspace_code))?
            .into_iter()
            .find(|policy| policy.agent_code == entry.agent_code)
            .is_some_and(|policy| !policy.enabled);
        if workspace_override_disabled {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        Ok(ResolvedAgentRuntime {
            system_fast_mode: entry.fast_mode,
            system_reasoning_effort: entry.reasoning_effort,
            agent_code: entry.agent_code,
            system_model_id: entry.model_id,
            runtime_type: entry.runtime_type,
            command_name: Some(entry.command_name),
            name: entry.name,
        })
    }

    pub fn enable_workspace_system_agent(
        &self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<ManagedSystemAgentRecord, AgentManagementError> {
        self.active_workspace_detail(workspace_code)?;
        let entry = self.required_system_agent(agent_code)?;
        if !entry.available {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        let _ = self
            .repository()
            .delete_workspace_system_policy(workspace_code, agent_code)?;
        Ok(self.workspace_system_agent_record(workspace_code, &entry))
    }

    pub fn disable_workspace_system_agent(
        &self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<ManagedSystemAgentRecord, AgentManagementError> {
        self.active_workspace_detail(workspace_code)?;
        let entry = self.required_system_agent(agent_code)?;
        if !entry.available {
            return Err(AgentManagementError::SystemAgentUnavailable);
        }
        let now = current_timestamp();
        self.repository()
            .upsert_workspace_system_policy(&WorkspaceSystemAgentPolicy {
                workspace_code: workspace_code.to_string(),
                agent_code: agent_code.to_string(),
                enabled: false,
                created_at: now.clone(),
                updated_at: now,
            })?;
        Ok(self.workspace_system_agent_record(workspace_code, &entry))
    }

    fn workspace_system_agent_record(
        &self,
        workspace_code: &str,
        entry: &SystemAgentRegistryEntry,
    ) -> ManagedSystemAgentRecord {
        let disabled = self
            .repository()
            .list_workspace_system_policies(Some(workspace_code))
            .ok()
            .and_then(|policies| {
                policies
                    .into_iter()
                    .find(|policy| policy.agent_code == entry.agent_code)
            })
            .is_some_and(|policy| !policy.enabled);
        let catalog = self.resolve_entry_model_catalog(entry);
        managed_system_record(entry, Some(disabled), catalog)
    }

    pub(super) fn required_system_agent(
        &self,
        agent_code: &str,
    ) -> Result<SystemAgentRegistryEntry, AgentManagementError> {
        self.repository()
            .list_system_agents()?
            .into_iter()
            .find(|entry| entry.agent_code == agent_code.trim())
            .ok_or(AgentManagementError::SystemAgentNotFound)
    }
}

fn managed_system_record(
    entry: &SystemAgentRegistryEntry,
    workspace_disabled_override: Option<bool>,
    catalog: CachedModelCatalogEntry,
) -> ManagedSystemAgentRecord {
    let mut models = catalog.models;
    if let Some(model_id) = entry.model_id.as_deref() {
        models.retain(|model| model.model_id == model_id);
        if models.is_empty() {
            models.push(SystemAgentModelRecord {
                supported_reasoning_efforts: Vec::new(),
                model_id: model_id.into(),
                display_name: model_id.into(),
                context_window_tokens: None,
            });
        }
    }
    let effective_enabled =
        entry.available && entry.enabled && !workspace_disabled_override.unwrap_or(false);
    ManagedSystemAgentRecord {
        agent_code: entry.agent_code.clone(),
        base_agent_code: entry.base_agent_code.clone(),
        model_id: entry.model_id.clone(),
        fast_mode: entry.fast_mode,
        reasoning_effort: entry.reasoning_effort,
        avatar_id: entry.avatar_id.clone(),
        name: entry.name.clone(),
        description: entry.description.clone(),
        agent_type: ManagedAgentType::System,
        runtime_type: entry.runtime_type,
        source: entry.source,
        inherited_from: workspace_disabled_override.map(|_| "Platform".to_string()),
        platform_enabled: workspace_disabled_override.map(|_| entry.enabled),
        workspace_override_disabled: workspace_disabled_override,
        status: if !entry.available {
            SystemAgentStatus::Unavailable
        } else if effective_enabled {
            SystemAgentStatus::Enabled
        } else {
            SystemAgentStatus::Disabled
        },
        enabled: effective_enabled,
        available: entry.available,
        models,
        model_cache_state: catalog.model_cache_state,
        models_updated_at: catalog.models_updated_at,
        last_scanned_at: entry.last_scanned_at.clone(),
        last_seen_at: entry.last_seen_at.clone(),
        last_error: entry.last_error.clone(),
    }
}

fn resolve_dsh_command(command: &str) -> String {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(path) = resolve_executable_path(trimmed) {
        return path.to_string_lossy().into_owned();
    }
    if trimmed != "dsh" {
        return trimmed.into();
    }
    #[cfg(target_os = "macos")]
    {
        let suffix = "DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh";
        let mut roots = vec![std::path::PathBuf::from("/Applications")];
        if let Some(home) = std::env::var_os("HOME") {
            roots.push(std::path::PathBuf::from(home).join("Applications"));
        }
        for root in roots {
            let path = root.join(suffix);
            if path.is_file() {
                return path.to_string_lossy().into_owned();
            }
        }
    }
    trimmed.into()
}
