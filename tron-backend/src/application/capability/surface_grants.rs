//! Host permission grants for capability surface packs.
//!
//! The application layer owns the storage port; SQLite is only the default
//! outbound adapter (`SqliteCapabilitySurfaceGrantRepository`). Only declared
//! `host.*` permissions are grantable — `tools.call`, `backend.call` and
//! `agent.read` are manifest declarations, not user grants.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// One persisted host permission grant.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySurfaceGrant {
    pub pack_id: String,
    pub permission: String,
    pub granted: bool,
    pub updated_at: String,
}

/// Storage port for host permission grants. Implementations must be safe to
/// share across request handlers; the SQLite adapter is the default one.
pub trait CapabilitySurfaceGrantRepository: Send + Sync {
    fn list(&self, pack_id: &str) -> Result<Vec<CapabilitySurfaceGrant>, String>;
    fn set(&self, grant: &CapabilitySurfaceGrant) -> Result<(), String>;
    fn remove(&self, pack_id: &str) -> Result<(), String>;
}

/// Application service used by HTTP handlers and the capability catalog.
#[derive(Clone)]
pub struct CapabilitySurfaceGrantService(Arc<dyn CapabilitySurfaceGrantRepository>);

impl CapabilitySurfaceGrantService {
    pub fn new(repository: impl CapabilitySurfaceGrantRepository + 'static) -> Self {
        Self(Arc::new(repository))
    }

    pub fn from_arc(repository: Arc<dyn CapabilitySurfaceGrantRepository>) -> Self {
        Self(repository)
    }

    pub fn list(&self, pack_id: &str) -> Result<Vec<CapabilitySurfaceGrant>, String> {
        self.0.list(pack_id)
    }

    /// Currently granted permissions for a pack, restricted to the pack's
    /// declared host permissions (stale rows for removed permissions are
    /// ignored and never surface to the frontend).
    pub fn granted_host_permissions(
        &self,
        pack_id: &str,
        declared: &[String],
    ) -> Result<Vec<String>, String> {
        let granted = self.0.list(pack_id)?;
        Ok(declared
            .iter()
            .filter(|permission| is_grantable_host_permission(permission))
            .filter(|permission| {
                granted
                    .iter()
                    .any(|record| record.permission == **permission && record.granted)
            })
            .cloned()
            .collect())
    }

    pub fn is_granted(&self, pack_id: &str, permission: &str) -> Result<bool, String> {
        Ok(self
            .0
            .list(pack_id)?
            .into_iter()
            .any(|record| record.permission == permission && record.granted))
    }

    /// Persist one grant decision. Only well-formed `host.*` permissions can
    /// be granted; callers must additionally check the declaration list.
    pub fn set(&self, pack_id: &str, permission: &str, granted: bool) -> Result<(), String> {
        if !is_grantable_host_permission(permission) {
            return Err("only declared host.* permissions are grantable".into());
        }
        self.0.set(&CapabilitySurfaceGrant {
            pack_id: pack_id.to_owned(),
            permission: permission.to_owned(),
            granted,
            updated_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        })
    }

    /// Persist a batch of grant decisions (validated by the HTTP handler).
    pub fn apply(&self, pack_id: &str, grants: &BTreeMap<String, bool>) -> Result<(), String> {
        for (permission, granted) in grants {
            self.set(pack_id, permission, *granted)?;
        }
        Ok(())
    }

    /// Drop every stored grant of an uninstalled pack.
    pub fn remove(&self, pack_id: &str) -> Result<(), String> {
        self.0.remove(pack_id)
    }
}

/// True when a permission is in the user-grantable `host.*` namespace.
pub fn is_grantable_host_permission(permission: &str) -> bool {
    let permission = permission.trim();
    permission.starts_with("host.")
        && permission.len() > "host.".len()
        && !permission.chars().any(char::is_whitespace)
}
