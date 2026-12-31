//! Schema-driven capability pack configuration, persisted independently of
//! archive versions. Built-in packs register their schema here; external packs
//! publish `config_schema` in `manifest.json`.
use super::FrameworkHost;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

pub(crate) use super::host_pack_registry::SMART_TOOL_POLICY_KEY;

/// The configuration surface of a pack, with write-only secrets removed from
/// `value` and reported through `configured_secret_paths`.
#[derive(Debug, Clone)]
pub(crate) struct PackConfigurationSnapshot {
    pub pack_id: String,
    pub configurable: bool,
    pub schema: Option<Value>,
    pub value: Value,
    pub default_value: Value,
    pub configured_secret_paths: Vec<String>,
    pub effective: bool,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) enum PackConfigurationError {
    NotFound,
    NotConfigurable,
    Invalid(String),
    SaveFailed(String),
}

impl std::fmt::Display for PackConfigurationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => formatter.write_str("capability pack was not found"),
            Self::NotConfigurable => formatter.write_str("capability pack is not configurable"),
            Self::Invalid(detail) => write!(formatter, "invalid configuration: {detail}"),
            Self::SaveFailed(detail) => write!(formatter, "configuration save failed: {detail}"),
        }
    }
}

impl std::error::Error for PackConfigurationError {}

/// Built-in packs with a host-registered configuration schema.
pub(crate) fn builtin_pack_configurable(id: &str) -> bool {
    builtin_pack_config_schema(id, "en-US").is_some()
}

fn builtin_pack_config_schema(id: &str, locale: &str) -> Option<Value> {
    super::host_pack_registry::host_pack_registry()
        .get(id)
        .and_then(|pack| pack.config_schema(locale))
}

fn localize_installed_schema(schema: &mut Value, id: &str, locale: &str) {
    if !crate::domain::computer_use::is_pack(id) {
        return;
    }
    let Some(lock_directory) = schema
        .get_mut("properties")
        .and_then(Value::as_object_mut)
        .and_then(|properties| properties.get_mut("lockDirectory"))
        .and_then(Value::as_object_mut)
    else {
        return;
    };
    lock_directory.insert(
        "title".into(),
        Value::String(
            tron_i18n::translate(
                locale,
                "tron.capability.pack_config.computer_use.lock_directory.title",
            )
            .into_owned(),
        ),
    );
    lock_directory.insert(
        "description".into(),
        Value::String(
            tron_i18n::translate(
                locale,
                "tron.capability.pack_config.computer_use.lock_directory.description",
            )
            .into_owned(),
        ),
    );
    lock_directory
        .entry("default")
        .or_insert_with(|| Value::String("~/.tron/computer-use/".into()));
}

/// Collect the defaults declared at the properties of an object schema.
fn extract_schema_defaults(schema: &Value) -> Value {
    if let Some(default) = schema.get("default") {
        return default.clone();
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("object") | None => {
            let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
                return Value::Null;
            };
            let mut defaults = Map::new();
            for (key, property) in properties {
                if let Some(default) = property.get("default") {
                    defaults.insert(key.clone(), default.clone());
                } else if property.get("type").and_then(Value::as_str) == Some("object") {
                    let nested = extract_schema_defaults(property);
                    if !nested.is_null() {
                        defaults.insert(key.clone(), nested);
                    }
                }
            }
            Value::Object(defaults)
        }
        _ => Value::Null,
    }
}

/// Object property paths flagged `writeOnly: true`.
fn write_only_paths(schema: &Value, prefix: &str, paths: &mut Vec<String>) {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return;
    };
    for (key, property) in properties {
        let path = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        if property.get("writeOnly").and_then(Value::as_bool) == Some(true) {
            paths.push(path.clone());
        }
        write_only_paths(property, &path, paths);
    }
}

fn path_segments(path: &str) -> Vec<&str> {
    path.split('.')
        .filter(|segment| !segment.is_empty())
        .collect()
}

fn value_at<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    let mut current = value;
    for segment in path_segments(path) {
        current = current.as_object()?.get(segment)?;
    }
    Some(current)
}

fn set_value_at(value: &mut Value, path: &str, replacement: Value) -> bool {
    let segments = path_segments(path);
    let Some((last, parents)) = segments.split_last() else {
        return false;
    };
    let mut current = value;
    for segment in parents {
        let Some(next) = current
            .as_object_mut()
            .and_then(|object| object.get_mut(*segment))
        else {
            return false;
        };
        current = next;
    }
    let Some(object) = current.as_object_mut() else {
        return false;
    };
    object.insert((*last).to_owned(), replacement);
    true
}

fn remove_value_at(value: &mut Value, path: &str) -> Option<Value> {
    let segments = path_segments(path);
    let (last, parents) = segments.split_last()?;
    let mut current = value;
    for segment in parents {
        current = current.as_object_mut()?.get_mut(*segment)?;
    }
    current.as_object_mut()?.remove(*last)
}

fn is_configured_secret(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

/// Remove write-only values from `value` and report which of them are set.
fn strip_write_only(value: &mut Value, paths: &[String]) -> Vec<String> {
    let mut configured = Vec::new();
    for path in paths {
        if value_at(value, path).is_some_and(is_configured_secret) {
            configured.push(path.clone());
        }
        remove_value_at(value, path);
    }
    configured
}

/// Fill blank write-only fields from the previously stored value so that
/// saving unrelated fields never clears an existing secret.
fn merge_write_only(value: &mut Value, previous: &Value, paths: &[String]) {
    for path in paths {
        let incoming = value_at(value, path);
        if incoming.is_some_and(is_configured_secret) {
            continue;
        }
        let Some(stored) = value_at(previous, path).filter(|stored| is_configured_secret(stored))
        else {
            continue;
        };
        if set_value_at(value, path, stored.clone()) {
            continue;
        }
        // The incoming object may omit the parent entirely; build it from the
        // path so the stored secret survives.
        let segments = path_segments(path);
        if segments.is_empty() {
            continue;
        }
        let mut nested = Value::Object(Map::new());
        set_value_at(&mut nested, path, stored.clone());
        if let (Some(current), Some(first)) = (value.as_object_mut(), segments.first()) {
            if let Some(target) = current.get_mut(*first) {
                merge_missing(target, &nested);
            } else {
                current.insert((*first).to_owned(), nested);
            }
        }
    }
}

fn merge_missing(target: &mut Value, source: &Value) {
    if let (Some(target), Some(source)) = (target.as_object_mut(), source.as_object()) {
        for (key, value) in source {
            match target.get_mut(key) {
                Some(existing) if existing.is_object() && value.is_object() => {
                    merge_missing(existing, value)
                }
                Some(_) => {}
                None => {
                    target.insert(key.clone(), value.clone());
                }
            }
        }
    }
}

fn validate_configuration(schema: &Value, value: &Value) -> Result<(), String> {
    let validator = jsonschema::options()
        .build(schema)
        .map_err(|error| error.to_string())?;
    if validator.is_valid(value) {
        return Ok(());
    }
    Err(validator
        .iter_errors(value)
        .map(|error| error.to_string())
        .collect::<Vec<_>>()
        .join("; "))
}

impl FrameworkHost {
    /// Selection used by the skill registry and per-pack discovery: the
    /// package's skill directories stay visible so the registry can scan them.
    pub(super) fn select_installed_pack(
        &self,
        manager: &eliteforge_agent_capability_runtime::CapabilityPackManager,
        id: &str,
    ) -> Result<eliteforge_agent_capability_runtime::ManagedCapabilityPack, String> {
        self.select_installed_pack_with(manager, id, false)
    }

    /// Selection used to build the runtime Framework: a package-provided
    /// SkillProvider owns runtime parsing, so the backend's own `framework.skills`
    /// implementation does not also contribute a filesystem skill source.
    pub(super) fn select_installed_pack_for_runtime(
        &self,
        manager: &eliteforge_agent_capability_runtime::CapabilityPackManager,
        id: &str,
    ) -> Result<eliteforge_agent_capability_runtime::ManagedCapabilityPack, String> {
        self.select_installed_pack_with(manager, id, true)
    }

    fn select_installed_pack_with(
        &self,
        manager: &eliteforge_agent_capability_runtime::CapabilityPackManager,
        id: &str,
        suppress_backend_skills: bool,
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
                validate_configuration(&pack.manifest.config_schema, &value)?;
            }
            let pack_id = pack.manifest.id.clone();
            let contributions =
                self.package_contribution_selection(&pack.manifest, suppress_backend_skills);
            // Contribution switches apply to every package in the graph, so a
            // dependency reached only through its consumer still honours a
            // disabled implementation (for example the OAuth2 engine toggle).
            configurations.insert(
                pack_id,
                CapabilityPackageConfiguration {
                    version,
                    value,
                    contributions: Some(contributions),
                },
            );
        }
        manager
            .select_configured(id, &semver::VersionReq::STAR, "tron", configurations)
            .map_err(|e| e.to_string())
    }

    /// Implementation, MCP and skill contributions of one package under the
    /// host's implementation switches. `suppress_backend_skills` clears the
    /// backend skill selection for runtime assembly only; the skill registry
    /// must keep it so it can scan the package's skill directories.
    pub(super) fn package_contribution_selection(
        &self,
        manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest,
        suppress_backend_skills: bool,
    ) -> eliteforge_agent_capability_runtime::CapabilityContributionSelection {
        let enabled_implementations: Vec<String> = manifest
            .implementations
            .iter()
            .filter(|implementation| self.is_implementation_enabled(&implementation.id))
            .map(|implementation| implementation.id.clone())
            .collect();
        let backend_skills = manifest.implementations.iter().any(|implementation| {
            implementation.extension == "framework.skills"
                && self.is_implementation_enabled(&implementation.id)
        });
        eliteforge_agent_capability_runtime::CapabilityContributionSelection {
            implementations: Some(enabled_implementations),
            mcp: Some(vec![]),
            // A package-provided SkillProvider owns runtime parsing; keep its
            // directories for the registry, not a second filesystem provider
            // with different frontmatter rules.
            skills: (suppress_backend_skills && backend_skills).then_some(vec![]),
            ..Default::default()
        }
    }

    /// Schema for a pack, with localized titles for built-in packs and the
    /// known `tron.computer-use` fields.
    fn pack_config_schema(&self, id: &str, locale: &str) -> Result<Option<Value>, String> {
        if let Some(schema) = builtin_pack_config_schema(id, locale) {
            return Ok(Some(schema));
        }
        if Self::builtin_pack(id) {
            return Ok(None);
        }
        let schema = super::super::capability_catalog::installed_manifest_config_schema(
            &self.0.pack_root,
            id,
        )?;
        Ok(schema.map(|mut schema| {
            localize_installed_schema(&mut schema, id, locale);
            schema
        }))
    }

    pub(super) fn pack_configuration(&self, id: &str) -> Result<Value, String> {
        if let Some(configuration) =
            super::capability_state::load_pack_configuration(&self.0.state_path, id)?
        {
            return Ok(configuration);
        }
        // Resolve tilde in the desktop process, including Windows under WSL2.
        // Only the host knows its product directory; the package consumes it.
        if crate::domain::computer_use::is_pack(id) {
            return Ok(json!({"lockDirectory": "~/.tron/computer-use/"}));
        }
        Ok(self
            .pack_config_schema(id, tron_i18n::DEFAULT_LOCALE.as_str())?
            .map(|schema| extract_schema_defaults(&schema))
            .unwrap_or(Value::Null))
    }

    pub(super) fn pack_runtime_configuration(&self, id: &str) -> Result<(String, Value), String> {
        let configuration = self.pack_configuration(id)?;
        let bytes = serde_json::to_vec(&configuration).map_err(|error| error.to_string())?;
        Ok((format!("{:x}", Sha256::digest(bytes)), configuration))
    }

    pub(crate) fn media_hydration_config(
        &self,
    ) -> eliteforge_agent_capability_official_local_first::tools::MediaHydrationConfig {
        use eliteforge_agent_capability_official_local_first::tools::{
            MEDIA_HYDRATION_PACK, MediaHydrationConfig,
        };
        let mut cfg = MediaHydrationConfig::default();
        if let Ok(value) = self.pack_configuration(MEDIA_HYDRATION_PACK) {
            if let Some(kb) = value.get("maxImageSizeKb").and_then(Value::as_u64) {
                cfg.max_image_size_bytes = (kb as usize).saturating_mul(1024);
            }
            if let Some(recent) = value.get("maxRecentImages").and_then(Value::as_u64) {
                cfg.max_recent_images = recent as usize;
            }
            if let Some(edge) = value.get("maxImageEdgePx").and_then(Value::as_u64) {
                cfg.max_image_edge_px = edge as u32;
            }
        }
        cfg.normalized()
    }

    pub(crate) fn external_agent_commands(&self) -> crate::config::SystemAgentConfig {
        let mut cfg = crate::config::SystemAgentConfig::default();
        if let Ok(value) =
            self.pack_configuration(super::host_pack_registry::EXTERNAL_AGENT_PACK_ID)
        {
            if let Some(cmd) = value.get("codexCommand").and_then(Value::as_str) {
                cfg.codex_command = cmd.trim().to_owned();
            }
            if let Some(cmd) = value.get("opencodeCommand").and_then(Value::as_str) {
                cfg.opencode_command = cmd.trim().to_owned();
            }
            if let Some(cmd) = value.get("dshCommand").and_then(Value::as_str) {
                cfg.dsh_command = cmd.trim().to_owned();
            }
            if let Some(cmd) = value.get("agyCommand").and_then(Value::as_str) {
                cfg.agy_command = cmd.trim().to_owned();
            }
        }
        cfg
    }

    /// One-time startup migration for legacy `systemAgents` entries in `application.yaml`.
    /// Persists them into `framework.external-agent` only when the pack has no stored
    /// configuration yet, then removes the legacy section from YAML so future resets stay reset.
    pub(crate) fn migrate_legacy_system_agents_config(&self, config_path: &std::path::Path) {
        let Ok(raw) = std::fs::read_to_string(config_path) else {
            return;
        };
        let Ok(mut doc) = serde_yaml::from_str::<serde_yaml::Value>(&raw) else {
            return;
        };
        let Some(root) = doc.as_mapping_mut() else {
            return;
        };
        let Some(legacy_value) = root.get(serde_yaml::Value::String("systemAgents".into())) else {
            return;
        };
        let defaults = crate::config::SystemAgentConfig::default();
        let read_field = |key: &str, default: &str| -> String {
            legacy_value
                .get(key)
                .and_then(serde_yaml::Value::as_str)
                .map(|s| s.trim().to_owned())
                .unwrap_or_else(|| default.to_owned())
        };
        let migrated = json!({
            "codexCommand": read_field("codexCommand", &defaults.codex_command),
            "opencodeCommand": read_field("opencodeCommand", &defaults.opencode_command),
            "dshCommand": read_field("dshCommand", &defaults.dsh_command),
            "agyCommand": read_field("agyCommand", &defaults.agy_command),
        });
        let pack_id = super::host_pack_registry::EXTERNAL_AGENT_PACK_ID;
        match super::capability_state::load_pack_configuration(&self.0.state_path, pack_id) {
            Ok(None) => {
                if let Err(error) = super::capability_state::persist_pack_configuration(
                    &self.0.state_path,
                    pack_id,
                    Some(migrated),
                ) {
                    tracing::warn!(%error, "failed to migrate legacy systemAgents into capability pack config");
                    return;
                }
            }
            Ok(Some(_)) => {}
            Err(error) => {
                tracing::warn!(%error, "failed to inspect capability pack config for legacy systemAgents migration");
                return;
            }
        }
        root.remove(serde_yaml::Value::String("systemAgents".into()));
        let Ok(next_yaml) = serde_yaml::to_string(&doc) else {
            return;
        };
        let parent = config_path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| std::path::Path::new("."));
        let write_result = (|| -> std::io::Result<()> {
            use std::io::Write;
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(next_yaml.as_bytes())?;
            file.persist(config_path).map_err(|error| error.error)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(config_path, std::fs::Permissions::from_mode(0o600));
            }
            Ok(())
        })();
        if let Err(error) = write_result {
            tracing::warn!(path = %config_path.display(), %error, "failed to remove migrated systemAgents section from application.yaml");
        } else {
            tracing::info!(path = %config_path.display(), "migrated legacy systemAgents config into framework.external-agent pack");
        }
    }

    pub(crate) fn pack_configuration_snapshot(
        &self,
        id: &str,
        locale: &str,
    ) -> Result<PackConfigurationSnapshot, PackConfigurationError> {
        if !self.is_pack_installed(id) {
            return Err(PackConfigurationError::NotFound);
        }
        let schema = self
            .pack_config_schema(id, locale)
            .map_err(PackConfigurationError::SaveFailed)?;
        let configurable = schema.is_some();
        let default_value = schema
            .as_ref()
            .map(extract_schema_defaults)
            .unwrap_or(Value::Null);
        let stored = super::capability_state::load_pack_configuration(&self.0.state_path, id)
            .map_err(PackConfigurationError::SaveFailed)?;
        let mut value = stored.unwrap_or_else(|| default_value.clone());
        let configured_secret_paths = match schema.as_ref() {
            Some(schema) => {
                let mut paths = Vec::new();
                write_only_paths(schema, "", &mut paths);
                strip_write_only(&mut value, &paths)
            }
            None => Vec::new(),
        };
        Ok(PackConfigurationSnapshot {
            pack_id: id.to_owned(),
            configurable,
            schema,
            value,
            default_value,
            configured_secret_paths,
            effective: self.is_pack_active(id),
            last_error: self.pack_errors().get(id).cloned(),
        })
    }

    pub(crate) async fn update_pack_configuration(
        &self,
        id: &str,
        value: Value,
        locale: &str,
    ) -> Result<PackConfigurationSnapshot, PackConfigurationError> {
        let _guard = self.0.config_lock.lock().await;
        self.ensure_open()
            .map_err(PackConfigurationError::SaveFailed)?;
        if !self.is_pack_installed(id) {
            return Err(PackConfigurationError::NotFound);
        }
        let schema = self
            .pack_config_schema(id, locale)
            .map_err(PackConfigurationError::SaveFailed)?
            .ok_or(PackConfigurationError::NotConfigurable)?;
        let previous = super::capability_state::load_pack_configuration(&self.0.state_path, id)
            .map_err(PackConfigurationError::SaveFailed)?;
        let defaults = extract_schema_defaults(&schema);
        let baseline = previous.clone().unwrap_or_else(|| defaults.clone());
        let mut merged = value;
        let mut paths = Vec::new();
        write_only_paths(&schema, "", &mut paths);
        merge_write_only(&mut merged, &baseline, &paths);
        validate_configuration(&schema, &merged).map_err(PackConfigurationError::Invalid)?;
        self.save_pack_configuration_locked(id, Some(merged), previous, locale)
            .await
    }

    pub(crate) async fn reset_pack_configuration(
        &self,
        id: &str,
        locale: &str,
    ) -> Result<PackConfigurationSnapshot, PackConfigurationError> {
        let _guard = self.0.config_lock.lock().await;
        self.ensure_open()
            .map_err(PackConfigurationError::SaveFailed)?;
        if !self.is_pack_installed(id) {
            return Err(PackConfigurationError::NotFound);
        }
        self.pack_config_schema(id, locale)
            .map_err(PackConfigurationError::SaveFailed)?
            .ok_or(PackConfigurationError::NotConfigurable)?;
        let previous = super::capability_state::load_pack_configuration(&self.0.state_path, id)
            .map_err(PackConfigurationError::SaveFailed)?;
        self.save_pack_configuration_locked(id, None, previous, locale)
            .await
    }

    /// Persist `next` and reload an already-enabled external pack. Any
    /// initialization failure restores `previous` and the prior runtime, so a
    /// bad configuration can never leave the pack unavailable.
    async fn save_pack_configuration_locked(
        &self,
        id: &str,
        next: Option<Value>,
        previous: Option<Value>,
        locale: &str,
    ) -> Result<PackConfigurationSnapshot, PackConfigurationError> {
        let enabled_external = !Self::builtin_pack(id)
            && self
                .0
                .capability_state
                .read()
                .unwrap()
                .get(id)
                .copied()
                .unwrap_or(false);
        if !enabled_external {
            super::capability_state::persist_pack_configuration(
                &self.0.state_path,
                id,
                next.clone(),
            )
            .map_err(PackConfigurationError::SaveFailed)?;
            self.clear_pack_and_dependent_failures(id);
            if let Some(pack) = super::host_pack_registry::host_pack_registry().get(id) {
                pack.on_configuration_changed(self).await;
            }
            return self.pack_configuration_snapshot(id, locale);
        }
        self.ensure_external_idle()
            .map_err(PackConfigurationError::SaveFailed)?;
        super::capability_state::persist_pack_configuration(&self.0.state_path, id, next.clone())
            .map_err(PackConfigurationError::SaveFailed)?;
        let reloaded = async {
            self.clear_pack_and_dependent_failures(id);
            self.invalidate_environment().await?;
            self.framework().await.map_err(|error| error.to_string())?;
            if self.pack_unavailable(id) {
                return Err(self.pack_errors().remove(id).unwrap_or_default());
            }
            Ok::<(), String>(())
        }
        .await;
        if let Err(error) = reloaded {
            // Roll back the stored configuration and rebuild with the old value.
            let _ = super::capability_state::persist_pack_configuration(
                &self.0.state_path,
                id,
                previous,
            );
            let _ = self.invalidate_environment().await;
            if self.framework().await.is_ok() && !self.pack_unavailable(id) {
                self.clear_pack_failure(id);
            }
            return Err(PackConfigurationError::SaveFailed(error));
        }
        self.clear_pack_failure(id);
        if let Some(pack) = super::host_pack_registry::host_pack_registry().get(id) {
            pack.on_configuration_changed(self).await;
        }
        self.pack_configuration_snapshot(id, locale)
    }
}
