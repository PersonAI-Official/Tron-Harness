//! Persist host-supplied package configuration independently of archive versions.
use super::FrameworkHost;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

impl FrameworkHost {
    pub(super) fn select_installed_pack(
        &self,
        manager: &eliteforge_agent_capability_runtime::CapabilityPackManager,
        id: &str,
    ) -> Result<eliteforge_agent_capability_runtime::ManagedCapabilityPack, String> {
        use eliteforge_agent_capability_runtime::CapabilityPackageConfiguration;
        let graph = manager
            .resolve(id, &semver::VersionReq::STAR)
            .map_err(|e| e.to_string())?;
        let mut configurations = std::collections::BTreeMap::new();
        for pack in graph {
            if pack.manifest.id != id && self.pack_unavailable(&pack.manifest.id) {
                return Err(self
                    .pack_errors()
                    .remove(&pack.manifest.id)
                    .unwrap_or_default());
            }
            let (version, value) = self.pack_runtime_configuration(&pack.manifest.id)?;
            if !pack.manifest.config_schema.is_null() {
                let schema = jsonschema::options()
                    .build(&pack.manifest.config_schema)
                    .map_err(|e| e.to_string())?;
                if !schema.is_valid(&value) {
                    return Err(schema
                        .iter_errors(&value)
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                        .join("; "));
                }
            }
            configurations.insert(
                pack.manifest.id,
                CapabilityPackageConfiguration {
                    version,
                    value,
                    contributions: None,
                },
            );
        }
        manager
            .select_configured(id, &semver::VersionReq::STAR, "tron", configurations)
            .map_err(|e| e.to_string())
    }

    pub(super) fn pack_configuration(&self, id: &str) -> Result<Value, String> {
        if let Some(configuration) =
            super::capability_state::load_pack_configuration(&self.0.state_path, id)?
        {
            return Ok(configuration);
        }
        // Resolve tilde in the desktop process, including Windows under WSL2.
        // Only the host knows its product directory; the package consumes it.
        Ok(if crate::domain::computer_use::is_pack(id) {
            json!({"lockDirectory": "~/.tron/computer-use/"})
        } else {
            Value::Null
        })
    }

    pub(super) fn pack_runtime_configuration(&self, id: &str) -> Result<(String, Value), String> {
        let configuration = self.pack_configuration(id)?;
        let bytes = serde_json::to_vec(&configuration).map_err(|error| error.to_string())?;
        Ok((format!("{:x}", Sha256::digest(bytes)), configuration))
    }
}
