//! Stable ownership for capability package resources.
pub mod center;
pub mod error;
pub mod github_registry;
pub mod pack_event_hub;
pub mod queue;
pub mod resource_kind;
pub mod route_permissions;
pub mod surface_grants;
pub mod surface_runtime;
pub use resource_kind::CapabilityResourceKind;
pub use github_registry::GitHubCapabilityRegistry;
pub use pack_event_hub::{PackEvent, PackEventHub};
pub use surface_grants::{
    CapabilitySurfaceGrant, CapabilitySurfaceGrantRepository, CapabilitySurfaceGrantService,
};
pub use surface_runtime::{
    CapabilitySurfaceService, SurfaceApiError, SurfaceCatalog, SurfaceCatalogPack,
    SurfacePermissionGrant, SurfacePermissions, SurfaceToolExecution, SurfaceToolInfo,
};
pub use queue::{
    CAPABILITY_CENTER_INSTALL_INCOMPLETE, CAPABILITY_OPERATION_LOG_LIMIT,
    CAPABILITY_QUEUE_ERROR_LIMIT, CAPABILITY_QUEUE_LIMIT, CAPABILITY_QUEUE_NAME_LIMIT,
    CAPABILITY_UNINSTALL_BUSY, CAPABILITY_UNINSTALL_INCOMPLETE, CAPABILITY_UNINSTALL_REFERENCED,
    CapabilityBatchEnqueueItem, CapabilityBatchEnqueueRecord, CapabilityEnqueueRecord,
    CapabilityOperationRecord, CapabilityQueueItem, CapabilityQueueOperation,
    CapabilityQueueOutcome, CapabilityQueueRepository, CapabilityQueueService,
    CapabilityQueueStatus,
};
use std::sync::{Arc, Mutex};
#[derive(Clone, Debug)]
pub struct CapabilityResource {
    pub pack_id: String,
    pub kind: CapabilityResourceKind,
    pub code: String,
    pub available: bool,
}
pub trait CapabilityResourceRepository: Send {
    fn list(&mut self) -> Result<Vec<CapabilityResource>, String>;
    fn register(&mut self, resources: &[CapabilityResource]) -> Result<(), String>;
    fn transition(&mut self, pack: &str, enabled: bool, agents: &[String]) -> Result<(), String>;
    fn remove(&mut self, pack: &str) -> Result<(), String>;
    fn retain_kind(
        &mut self,
        kind: CapabilityResourceKind,
        owners: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String>;
}
struct ResourceState {
    repository: Box<dyn CapabilityResourceRepository>,
    resources:
        Option<std::collections::BTreeMap<(CapabilityResourceKind, String), CapabilityResource>>,
    revision: u64,
}
impl ResourceState {
    fn load(&mut self) -> Result<(), String> {
        if self.resources.is_none() {
            self.resources = Some(
                self.repository
                    .list()?
                    .into_iter()
                    .map(|r| ((r.kind, r.code.clone()), r))
                    .collect(),
            );
        }
        Ok(())
    }
    fn invalidate(&mut self) {
        self.resources = None;
        self.revision = self.revision.wrapping_add(1);
    }
}
#[derive(Clone)]
pub struct CapabilityResources(
    Arc<Mutex<ResourceState>>,
    Arc<Mutex<()>>,
    Arc<Mutex<std::collections::BTreeSet<String>>>,
    Arc<Mutex<std::collections::BTreeSet<(CapabilityResourceKind, String)>>>,
);
impl CapabilityResources {
    pub fn new(repo: impl CapabilityResourceRepository + 'static) -> Self {
        Self(
            Arc::new(Mutex::new(ResourceState {
                repository: Box::new(repo),
                resources: None,
                revision: 0,
            })),
            Arc::new(Mutex::new(())),
            Default::default(),
            Default::default(),
        )
    }
    pub fn set_uninstalled(
        &self,
        resources: std::collections::BTreeSet<(CapabilityResourceKind, String)>,
    ) {
        *self.3.lock().unwrap() = resources;
    }
    pub fn is_installed(&self, kind: CapabilityResourceKind, code: &str) -> bool {
        !self
            .3
            .lock()
            .unwrap()
            .contains(&(kind, code.to_owned()))
    }
    pub fn assignment_guard(&self) -> std::sync::MutexGuard<'_, ()> {
        self.1.lock().unwrap()
    }
    pub fn list(&self) -> Result<Vec<CapabilityResource>, String> {
        let mut state = self.0.lock().unwrap();
        state.load()?;
        let mut items: Vec<_> = state
            .resources
            .as_ref()
            .unwrap()
            .values()
            .cloned()
            .collect();
        let pending = self.2.lock().unwrap();
        for item in &mut items {
            item.available &= !pending.contains(&item.pack_id);
        }
        Ok(items)
    }
    pub fn register(&self, resources: &[CapabilityResource]) -> Result<(), String> {
        let mut state = self.0.lock().unwrap();
        state.invalidate();
        state.repository.register(resources)
    }
    pub fn transition(&self, pack: &str, enabled: bool, agents: &[String]) -> Result<(), String> {
        let _guard = self.assignment_guard();
        self.2.lock().unwrap().insert(pack.into());
        let mut state = self.0.lock().unwrap();
        state.invalidate();
        state.repository.transition(pack, enabled, agents)?;
        self.2.lock().unwrap().remove(pack);
        Ok(())
    }
    pub fn remove(&self, pack: &str) -> Result<(), String> {
        let _guard = self.assignment_guard();
        self.2.lock().unwrap().insert(pack.into());
        let mut state = self.0.lock().unwrap();
        state.invalidate();
        state.repository.remove(pack)?;
        self.2.lock().unwrap().remove(pack);
        Ok(())
    }
    /// Reconcile package ownership for one resource kind.
    pub fn retain_kind(
        &self,
        kind: CapabilityResourceKind,
        owners: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        let mut state = self.0.lock().unwrap();
        state.invalidate();
        state.repository.retain_kind(kind, owners)
    }
    pub fn resource(
        &self,
        kind: CapabilityResourceKind,
        code: &str,
    ) -> Result<Option<CapabilityResource>, String> {
        let mut state = self.0.lock().unwrap();
        state.load()?;
        let mut resource = state
            .resources
            .as_ref()
            .unwrap()
            .get(&(kind, code.to_owned()))
            .cloned();
        if let Some(resource) = &mut resource {
            resource.available &= !self.2.lock().unwrap().contains(&resource.pack_id);
        }
        Ok(resource)
    }
    pub(crate) fn revision(&self) -> u64 {
        self.0.lock().unwrap().revision
    }

    pub fn available(&self, kind: CapabilityResourceKind, code: &str) -> bool {
        self.is_installed(kind, code)
            && self
                .resource(kind, code)
                .is_ok_and(|r| r.is_none_or(|r| r.available))
    }
}

/// True when `category` belongs to capability pack `pack_id`'s own category
/// namespace: `pack.<packId>` itself or a descendant (`pack.<packId>.<...>`).
///
/// A raw `<packId>` prefix is deliberately not ownership: a pack id such as
/// `system` or `tron` would otherwise claim built-in categories.
pub fn category_owned_by_pack(pack_id: &str, category: &str) -> bool {
    let namespace = format!("pack.{pack_id}");
    category == namespace
        || category
            .strip_prefix(&namespace)
            .is_some_and(|suffix| suffix.starts_with('.'))
}
