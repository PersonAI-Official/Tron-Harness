//! Faults belong to optional packages, never to the shared conversation runtime.
use super::*;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct PackFailure {
    message: String,
    pub blocks_runtime: bool,
}

impl FrameworkHost {
    pub(super) fn blocked_pack_ids(&self) -> std::collections::BTreeSet<String> {
        self.0
            .pack_failures
            .read()
            .unwrap()
            .iter()
            .filter(|(_, failure)| failure.blocks_runtime)
            .map(|(id, _)| id.clone())
            .collect()
    }
    pub fn pack_errors(&self) -> BTreeMap<String, String> {
        self.0
            .pack_failures
            .read()
            .unwrap()
            .iter()
            .map(|(id, failure)| (id.clone(), failure.message.clone()))
            .collect()
    }

    pub(in crate::application::agent::framework_runtime) fn pack_unavailable(
        &self,
        id: &str,
    ) -> bool {
        self.0
            .pack_failures
            .read()
            .unwrap()
            .get(id)
            .is_some_and(|failure| failure.blocks_runtime)
    }

    pub(in crate::application::agent::framework_runtime) fn record_pack_failure(
        &self,
        id: &str,
        message: String,
        blocks_runtime: bool,
    ) {
        tracing::warn!(pack = id, %message, blocks_runtime, "capability package isolated");
        let (snapshot, effective_blocks_runtime) = {
            let mut failures = self.0.pack_failures.write().unwrap();
            let blocks_runtime =
                blocks_runtime || failures.get(id).is_some_and(|f| f.blocks_runtime);
            failures.insert(
                id.to_owned(),
                PackFailure {
                    message,
                    blocks_runtime,
                },
            );
            (failures.clone(), blocks_runtime)
        };
        if let Err(error) = capability_state::persist_pack_failures(&self.0.state_path, snapshot) {
            tracing::error!(%error, pack = id, "failed to persist capability package failure");
        }
        // A runtime isolation changes the pack's availability: surface
        // subscribers must reload the catalog and drop stale UI state instead
        // of waiting for an unrelated enable/disable cycle.
        if effective_blocks_runtime {
            self.pack_event_hub().publish_invalidated(id);
        }
        if let Some(pack) = super::host_pack_registry::host_pack_registry().get(id) {
            pack.on_availability_changed(self);
        }
    }

    pub(super) fn clear_pack_failure(&self, id: &str) {
        let snapshot = {
            let mut failures = self.0.pack_failures.write().unwrap();
            failures.remove(id);
            failures.clone()
        };
        if let Err(error) = capability_state::persist_pack_failures(&self.0.state_path, snapshot) {
            tracing::error!(%error, pack = id, "failed to clear capability package failure");
        }
        if let Some(pack) = super::host_pack_registry::host_pack_registry().get(id) {
            pack.on_availability_changed(self);
        }
    }

    /// Clear failures on `id` and every installed package that directly or
    /// transitively depends on `id`, so reinstalling, upgrading, enabling, or
    /// reconfiguring a base package automatically re-evaluates its isolated
    /// dependents on the next reconciliation and framework rebuild.
    ///
    /// Returns the dependent pack IDs whose failures were cleared (excluding `id`).
    pub(super) fn clear_pack_and_dependent_failures(&self, id: &str) -> Vec<String> {
        self.clear_pack_failure(id);
        let dependents = self.transitive_installed_dependents(id);
        if dependents.is_empty() {
            return Vec::new();
        }
        let mut cleared = Vec::new();
        let snapshot = {
            let mut failures = self.0.pack_failures.write().unwrap();
            for dep_id in &dependents {
                if failures.remove(dep_id).is_some() {
                    cleared.push(dep_id.clone());
                }
            }
            failures.clone()
        };
        if cleared.is_empty() {
            return cleared;
        }
        if let Err(error) = capability_state::persist_pack_failures(&self.0.state_path, snapshot) {
            tracing::error!(
                %error,
                pack = id,
                "failed to clear dependent capability package failures"
            );
        }
        for dep_id in &cleared {
            self.pack_event_hub().publish_invalidated(dep_id);
            if let Some(pack) = super::host_pack_registry::host_pack_registry().get(dep_id) {
                pack.on_availability_changed(self);
            }
        }
        cleared
    }

    fn transitive_installed_dependents(&self, id: &str) -> Vec<String> {
        let Ok(manifests) = latest_installed_manifests(&self.0.pack_root) else {
            return Vec::new();
        };
        let mut reverse: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (_, _, manifest) in &manifests {
            for dep in &manifest.dependencies {
                reverse
                    .entry(dep.id.clone())
                    .or_default()
                    .push(manifest.id.clone());
            }
        }
        let mut visited = std::collections::BTreeSet::new();
        let mut queue = std::collections::VecDeque::new();
        visited.insert(id.to_owned());
        queue.push_back(id.to_owned());
        let mut dependents = Vec::new();
        while let Some(current) = queue.pop_front() {
            if let Some(children) = reverse.get(&current) {
                for child in children {
                    if visited.insert(child.clone()) {
                        dependents.push(child.clone());
                        queue.push_back(child.clone());
                    }
                }
            }
        }
        dependents
    }

    pub(super) fn isolate_plugin_error(&self, error: &fw::AgentError) -> bool {
        use eliteforge_agent_plugin_core::PluginError;
        if let fw::AgentError::WithCleanup { primary, .. } = error {
            return self.isolate_plugin_error(primary);
        }
        if let fw::AgentError::Capability(error) = error {
            use fw::CapabilityError;
            let candidates = match error {
                CapabilityError::DuplicatePack { pack }
                | CapabilityError::EmptyCapabilityId { pack } => vec![pack.clone()],
                CapabilityError::DuplicateCapabilityId {
                    first_pack,
                    second_pack,
                    ..
                }
                | CapabilityError::InstancePackConflict {
                    first_pack,
                    second_pack,
                    ..
                } => {
                    vec![second_pack.clone(), first_pack.clone()]
                }
                CapabilityError::PackCycle { packs } => packs.clone(),
                CapabilityError::DependencyCycle { capabilities } => capabilities.clone(),
                CapabilityError::EmptyInstance { capability }
                | CapabilityError::EmptyFactorySignature { capability }
                | CapabilityError::MissingDependency { capability, .. }
                | CapabilityError::PluginIdConflict { capability }
                | CapabilityError::ConfigurationType { capability, .. }
                | CapabilityError::InstanceType { capability, .. } => vec![capability.clone()],
                CapabilityError::InstanceFactoryConflict {
                    second_capability, ..
                } => vec![second_capability.clone()],
                _ => vec![],
            };
            let installed = self.0.installed_packs.read().unwrap();
            let registry = super::host_pack_registry::host_pack_registry();
            let owner = candidates.iter().find_map(|candidate| {
                installed
                    .iter()
                    .find(|(id, plugins)| *id == candidate || plugins.contains(candidate))
                    .map(|(id, _)| id.clone())
                    .or_else(|| registry.contains(candidate).then(|| candidate.clone()))
                    .or_else(|| registry.plugin_owner(candidate).map(str::to_owned))
            });
            drop(installed);
            if let Some(owner) = owner
                .filter(|id| self.pack_lifecycle(id).can_disable() && !self.pack_unavailable(id))
            {
                self.record_pack_failure(&owner, error.to_string(), true);
                return true;
            }
            return false;
        }
        let fw::AgentError::Plugin(error) = error else {
            return false;
        };
        let plugin = match error {
            PluginError::InstallationFailed { plugin, .. }
            | PluginError::ReadyFailed { plugin, .. }
            | PluginError::MissingDependency { plugin, .. }
            | PluginError::DuplicateService { plugin, .. }
            | PluginError::ServiceKindConflict { plugin, .. }
            | PluginError::DuplicateExtension { plugin, .. }
            | PluginError::ExtensionKindConflict { plugin, .. } => plugin,
            PluginError::DuplicatePluginId { id } => id,
            _ => return false,
        };
        let owner = self
            .0
            .installed_packs
            .read()
            .unwrap()
            .iter()
            .find(|(_, plugins)| plugins.contains(plugin))
            .map(|(id, _)| id.clone())
            .or_else(|| {
                super::host_pack_registry::host_pack_registry()
                    .plugin_owner(plugin)
                    .map(str::to_owned)
            });
        let Some(owner) = owner else { return false };
        if !self.pack_lifecycle(&owner).can_disable() || self.pack_unavailable(&owner) {
            return false;
        }
        self.record_pack_failure(&owner, error.to_string(), true);
        true
    }
}
