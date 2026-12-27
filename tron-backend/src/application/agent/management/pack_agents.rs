//! Persistence helpers and policy projections for pack-owned internal agents.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::RwLock;

#[derive(Debug, Clone, Default)]
pub(crate) struct PackAgentIsolation {
    pub isolated: bool,
    pub agents: BTreeSet<String>,
}

fn isolation_registry() -> &'static RwLock<BTreeMap<String, PackAgentIsolation>> {
    static REGISTRY: std::sync::OnceLock<RwLock<BTreeMap<String, PackAgentIsolation>>> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| RwLock::new(BTreeMap::new()))
}

/// Replace the in-process pack isolation snapshot. Called by the host's
/// `host_agents::reconcile` after every capability lifecycle reconcile.
pub(crate) fn replace_pack_agent_isolation(snapshot: BTreeMap<String, PackAgentIsolation>) {
    if let Ok(mut registry) = isolation_registry().write() {
        *registry = snapshot;
    }
}

/// True when a pack opted into isolation and the agent is not one of the pack's
/// declared agents. `pack_id` is the owning capability pack of the tool.
pub(crate) fn pack_isolated_from_agent(pack_id: &str, agent_code: &str) -> bool {
    isolation_registry()
        .read()
        .map(|registry| {
            registry
                .get(pack_id)
                .is_some_and(|entry| entry.isolated && !entry.agents.contains(agent_code))
        })
        .unwrap_or(false)
}

/// Broad `AllTools`-style selection must not auto-inherit an isolated pack's
/// tools for other agents. Explicit `SelectedTools`/`SelectedCategories`
/// assignments are never filtered.
pub(crate) fn tool_excluded_by_pack_isolation(
    agent_code: &str,
    mode: ToolAssignmentMode,
    tool: &ToolCatalogRecord,
) -> bool {
    let broad = matches!(
        mode,
        ToolAssignmentMode::AllTools
            | ToolAssignmentMode::AllPlatformTools
            | ToolAssignmentMode::AllReadOnlyTools
    );
    if !broad {
        return false;
    }
    let Some(pack_id) = tool.source.pack_id.as_deref() else {
        return false;
    };
    pack_isolated_from_agent(pack_id, agent_code)
}

impl AgentManagementService {
    /// Raw persisted platform internal agent configs (built-ins excluded), used
    /// by capability reconcile to update or retire pack-owned agents.
    pub fn platform_internal_agent_configs_for_reconcile(
        &self,
    ) -> Result<Vec<PlatformInternalAgentConfig>, AgentManagementError> {
        self.repository().list_platform_internal_agent_configs()
    }

    /// Create or update a pack-owned platform internal agent. Manifest data is
    /// authoritative for identity/policy; runtime budgets are preserved by the
    /// caller when it passes the existing config.
    pub fn upsert_pack_internal_agent_config(
        &self,
        config: &PlatformInternalAgentConfig,
    ) -> Result<(), AgentManagementError> {
        if config.agent_code.trim().is_empty() || config.agent_code.len() > 64 {
            return Err(AgentManagementError::InternalAgentCodeInvalid);
        }
        internal_definitions::validate_definition(&config.name, &config.role_prompt)?;
        self.repository()
            .upsert_platform_internal_agent_config(config)
    }

    /// Remove one pack-owned platform agent config (uninstall or stale reconcile).
    pub fn delete_pack_internal_agent_config(
        &self,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        self.repository()
            .delete_platform_internal_agent_config(agent_code)
    }
}
