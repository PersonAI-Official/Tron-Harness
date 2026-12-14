//! Profile-scoped read-through metadata. Writes invalidate under the same lock;
//! capability changes also invalidate because uninstall removes tool settings.
use super::*;
use std::collections::HashSet;
use tron_harness_capability::ToolPermissionSetting;

#[derive(Default)]
pub(super) struct ToolMetadataCache {
    revision: u64,
    permissions: Option<Vec<ToolPermissionSetting>>,
    discovered: Option<Vec<ToolCatalogRecord>>,
}
impl AgentManagementService {
    fn metadata_cache(&self) -> std::sync::MutexGuard<'_, ToolMetadataCache> {
        let mut cache = self.tool_metadata.lock().unwrap();
        let revision = self.capabilities.get().map_or(0, |c| c.revision());
        if cache.revision != revision {
            *cache = ToolMetadataCache {
                revision,
                ..Default::default()
            };
        }
        cache
    }
    pub(super) fn cached_tool_permissions(
        &self,
    ) -> Result<Vec<ToolPermissionSetting>, AgentManagementError> {
        let mut cache = self.metadata_cache();
        if cache.permissions.is_none() {
            cache.permissions = Some(self.repository().list_tool_permissions()?);
        }
        Ok(cache.permissions.as_ref().unwrap().clone())
    }
    pub(super) fn cached_discovered_tools(
        &self,
    ) -> Result<Vec<ToolCatalogRecord>, AgentManagementError> {
        let mut cache = self.metadata_cache();
        if cache.discovered.is_none() {
            cache.discovered = Some(self.repository().list_discovered_tools()?);
        }
        Ok(cache.discovered.as_ref().unwrap().clone())
    }
    pub(super) fn cached_tool_by_name(
        &self,
        name: &str,
    ) -> Result<Option<ToolCatalogRecord>, AgentManagementError> {
        let mut cache = self.metadata_cache();
        if cache.discovered.is_none() {
            cache.discovered = Some(self.repository().list_discovered_tools()?);
        }
        Ok(cache
            .discovered
            .as_ref()
            .unwrap()
            .iter()
            .find(|r| r.tool_name == name)
            .cloned())
    }
    pub(super) fn cached_tool_permission(
        &self,
        code: &str,
    ) -> Result<ToolPermissionSetting, AgentManagementError> {
        let mut cache = self.metadata_cache();
        if cache.permissions.is_none() {
            cache.permissions = Some(self.repository().list_tool_permissions()?);
        }
        Ok(cache
            .permissions
            .as_ref()
            .unwrap()
            .iter()
            .find(|s| s.tool_code == code)
            .cloned()
            .unwrap_or_else(|| ToolPermissionSetting::default_for(code)))
    }
    pub(super) fn save_tool_permissions(
        &self,
        settings: &[ToolPermissionSetting],
    ) -> Result<(), AgentManagementError> {
        let mut cache = self.metadata_cache();
        cache.permissions = None;
        self.repository().replace_tool_permissions(settings)?;
        cache.permissions = Some(settings.to_vec());
        Ok(())
    }
    pub(super) fn remember_tool(
        &self,
        tool: &ToolCatalogRecord,
    ) -> Result<(), AgentManagementError> {
        self.remember_tools(std::slice::from_ref(tool))
    }
    pub(crate) fn remember_tools(
        &self,
        tools: &[ToolCatalogRecord],
    ) -> Result<(), AgentManagementError> {
        self.sync_catalog_tools(tools, &HashSet::new(), &HashSet::new())
    }
    pub(crate) fn sync_catalog_tools(
        &self,
        tools: &[ToolCatalogRecord],
        owner_plugins: &HashSet<String>,
        owner_packs: &HashSet<String>,
    ) -> Result<(), AgentManagementError> {
        let mut cache = self.metadata_cache();
        if cache.discovered.is_none() {
            cache.discovered = Some(self.repository().list_discovered_tools()?);
        }
        let records = cache.discovered.as_ref().unwrap();
        let active_codes: HashSet<&str> = tools.iter().map(|t| t.tool_code.as_str()).collect();
        let stale: Vec<String> = if owner_plugins.is_empty() && owner_packs.is_empty() {
            Vec::new()
        } else {
            records
                .iter()
                .filter(|r| {
                    !active_codes.contains(r.tool_code.as_str())
                        && (r
                            .source
                            .plugin_id
                            .as_deref()
                            .is_some_and(|id| owner_plugins.contains(id))
                            || r.source
                                .pack_id
                                .as_deref()
                                .is_some_and(|id| owner_packs.contains(id)))
                })
                .map(|r| r.tool_code.clone())
                .collect()
        };
        let changed = tools
            .iter()
            .filter(|tool| {
                !records.iter().any(|r| {
                    r.tool_code == tool.tool_code
                        && serde_json::to_value(r).ok() == serde_json::to_value(tool).ok()
                })
            })
            .cloned()
            .collect::<Vec<_>>();
        if stale.is_empty() && changed.is_empty() {
            return Ok(());
        }
        let mut records = cache.discovered.take().unwrap();
        if !stale.is_empty() {
            self.repository().forget_discovered_tools(&stale)?;
            let stale_set: HashSet<&str> = stale.iter().map(String::as_str).collect();
            records.retain(|r| !stale_set.contains(r.tool_code.as_str()));
        }
        if !changed.is_empty() {
            self.repository().remember_discovered_tools(&changed)?;
            for tool in changed {
                records.retain(|r| r.tool_code != tool.tool_code);
                records.push(tool);
            }
        }
        records.sort_by(|a, b| a.tool_code.cmp(&b.tool_code));
        cache.discovered = Some(records);
        Ok(())
    }

    pub(super) fn prune_stale_official_discovered_tools(&self) -> Result<(), AgentManagementError> {
        let mut cache = self.metadata_cache();
        if cache.discovered.is_none() {
            cache.discovered = Some(self.repository().list_discovered_tools()?);
        }
        let stale: Vec<String> = cache
            .discovered
            .as_ref()
            .unwrap()
            .iter()
            .filter(|record| {
                crate::application::agent::tool_catalog::is_official_remote_source(&record.source)
                    && !crate::application::agent::tool_catalog::is_fixed_code(&record.tool_code)
            })
            .map(|record| record.tool_code.clone())
            .collect();
        if stale.is_empty() {
            return Ok(());
        }
        let mut records = cache.discovered.take().unwrap();
        self.repository().forget_discovered_tools(&stale)?;
        let stale_set: HashSet<&str> = stale.iter().map(String::as_str).collect();
        records.retain(|record| !stale_set.contains(record.tool_code.as_str()));
        cache.discovered = Some(records);
        cache.permissions = None;
        self.repository().forget_tool_permissions(&stale)?;
        Ok(())
    }

    pub(super) fn forget_pack_tool_records(
        &self,
        pack_id: &str,
        owner_plugins: &HashSet<String>,
        declared_tool_codes: &HashSet<String>,
    ) -> Result<(), AgentManagementError> {
        let mut cache = self.metadata_cache();
        if cache.discovered.is_none() {
            cache.discovered = Some(self.repository().list_discovered_tools()?);
        }
        let records = cache.discovered.as_ref().unwrap();
        let mut stale = Vec::new();
        let mut permission_codes: HashSet<String> = HashSet::new();
        for record in records {
            let owned_by_other_pack = record
                .source
                .pack_id
                .as_deref()
                .is_some_and(|other| other != pack_id);
            if owned_by_other_pack {
                continue;
            }
            let matches_pack = record.source.pack_id.as_deref() == Some(pack_id)
                || record
                    .source
                    .plugin_id
                    .as_deref()
                    .is_some_and(|id| owner_plugins.contains(id))
                || record
                    .source
                    .provider_id
                    .as_deref()
                    .is_some_and(|id| owner_plugins.contains(id))
                || declared_tool_codes.contains(&record.tool_code);
            if matches_pack {
                stale.push(record.tool_code.clone());
                permission_codes.insert(record.tool_code.clone());
            }
        }
        for code in declared_tool_codes {
            if !records.iter().any(|r| {
                &r.tool_code == code
                    && r.source
                        .pack_id
                        .as_deref()
                        .is_some_and(|other| other != pack_id)
            }) {
                permission_codes.insert(code.clone());
            }
        }
        if !stale.is_empty() {
            let mut records = cache.discovered.take().unwrap();
            self.repository().forget_discovered_tools(&stale)?;
            let stale_set: HashSet<&str> = stale.iter().map(String::as_str).collect();
            records.retain(|r| !stale_set.contains(r.tool_code.as_str()));
            cache.discovered = Some(records);
        }
        if !permission_codes.is_empty() {
            let codes = permission_codes.into_iter().collect::<Vec<_>>();
            cache.permissions = None;
            self.repository().forget_tool_permissions(&codes)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::outbound::persistence::{
        SqliteAgentManagementRepository, SqliteWorkspaceRepository,
    };
    use crate::application::workspace::WorkspaceService;
    use crate::config::SystemAgentConfig;
    use crate::domain::agent::{ToolAvailabilityState, ToolOperationKind};
    use std::collections::HashSet;

    fn stub_record(
        tool_code: &str,
        tool_name: &str,
        plugin_id: Option<&str>,
        pack_id: Option<&str>,
    ) -> ToolCatalogRecord {
        ToolCatalogRecord {
            display: None,
            tool_code: tool_code.into(),
            tool_name: tool_name.into(),
            domain_code: "command".into(),
            category: None,
            source: eliteforge_agent_core::ToolSource {
                provider_id: plugin_id.or(pack_id).map(str::to_owned),
                plugin_id: plugin_id.map(str::to_owned),
                pack_id: pack_id.map(str::to_owned),
                adapter_id: None,
            },
            name: tool_name.into(),
            description: String::new(),
            operation_kind: ToolOperationKind::Query,
            input_schema: serde_json::json!({}),
            module_owner: String::new(),
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary: String::new(),
        }
    }

    #[test]
    fn sync_catalog_tools_prunes_removed_plugin_and_pack_tools_and_keeps_unrelated_ones() {
        let mut repository =
            SqliteAgentManagementRepository::connect(":memory:").expect("sqlite agent repo");
        repository
            .remember_discovered_tools(&[
                stub_record(
                    "bash.task_read",
                    "command_exec_read",
                    Some("framework.local.scoped.tools"),
                    None,
                ),
                stub_record(
                    "system.command.list",
                    "command_exec_list",
                    Some("framework.local.scoped.tools"),
                    None,
                ),
                stub_record("pack.removed", "pack_removed", None, Some("pack.demo")),
                stub_record("mcp.github.issues", "mcp_issues", Some("mcp:github"), None),
            ])
            .expect("seed discovered tools");

        let workspaces = WorkspaceService::new(
            SqliteWorkspaceRepository::connect(":memory:").expect("sqlite workspace repo"),
        );
        let config = SystemAgentConfig {
            codex_command: String::new(),
            opencode_command: String::new(),
            dsh_command: String::new(),
        };
        let service = AgentManagementService::new(repository, workspaces, &config);

        let active = vec![stub_record(
            "system.command.list",
            "command_exec_list",
            Some("framework.local.scoped.tools"),
            None,
        )];
        let owner_plugins = HashSet::from(["framework.local.scoped.tools".to_owned()]);
        let owner_packs = HashSet::from(["pack.demo".to_owned()]);
        service
            .sync_catalog_tools(&active, &owner_plugins, &owner_packs)
            .expect("sync succeeds");

        let remaining: Vec<String> = service
            .cached_discovered_tools()
            .unwrap()
            .into_iter()
            .map(|r| r.tool_code)
            .collect();
        assert_eq!(remaining, vec!["mcp.github.issues", "system.command.list"]);
        // Also verify persistence directly (not just cache).
        assert_eq!(
            service
                .repository()
                .list_discovered_tools()
                .unwrap()
                .into_iter()
                .map(|r| r.tool_code)
                .collect::<Vec<_>>(),
            vec!["mcp.github.issues", "system.command.list"]
        );
    }
}
