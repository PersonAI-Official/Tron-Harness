use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use rand::RngCore;
use serde::Deserialize;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

use super::{
    AppConfig, ConfigError, HttpClientProfileConfig, HttpClientProfilesConfig, RemoteAccessConfig,
    SystemAgentConfig, mineru::MineruFileConfig, paths::default_application_config_path_from_home,
    paths::normalize_storage_path, resource::ResourceFileConfig, variable_crypto,
};

#[path = "file_event_bus.rs"]
mod file_event_bus;
#[path = "file_migrations.rs"]
mod file_migrations;
#[path = "file_short_term_memory.rs"]
mod file_short_term_memory;

use file_event_bus::EventBusFileConfig;
use file_short_term_memory::ShortTermMemoryFileConfig;

#[cfg(unix)]
fn restrict_config_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
}

#[cfg(not(unix))]
fn restrict_config_permissions(_path: &Path) {}

impl AppConfig {
    pub fn from_application_yaml() -> Result<Self, ConfigError> {
        let path = env::var("TRON_BACKEND_APPLICATION_CONFIG_PATH")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(default_application_config_path_from_home()));
        if path == PathBuf::from(default_application_config_path_from_home()) {
            Self::initialize_default_config(&path)?;
        }
        Self::from_yaml_file(path)
    }

    fn initialize_default_config(path: &Path) -> Result<(), ConfigError> {
        if path.exists() {
            return Ok(());
        }
        let config_error = |source| ConfigError::ConfigFileWriteFailed {
            path: path.display().to_string(),
            source,
        };
        let parent = path.parent().ok_or_else(|| {
            config_error(std::io::Error::other("configuration path has no parent"))
        })?;
        fs::create_dir_all(parent).map_err(&config_error)?;
        let mut key = [0_u8; 16];
        rand::rng().fill_bytes(&mut key);
        let content = include_str!("../../application.yaml")
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("keyBase64:") {
                    let indent = &line[..line.len() - line.trim_start().len()];
                    format!("{indent}keyBase64: {}", BASE64.encode(key))
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(&config_error)?;
        file.write_all(content.as_bytes()).map_err(&config_error)?;
        match file.persist_noclobber(path) {
            Ok(_) => {
                restrict_config_permissions(path);
                Ok(())
            }
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(config_error(error.error)),
        }
    }

    pub fn from_yaml_file(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let raw_content =
            fs::read_to_string(path).map_err(|source| ConfigError::ConfigFileReadFailed {
                path: path.display().to_string(),
                source,
            })?;
        let effective_content = file_migrations::migrate_yaml_content(&raw_content, path);
        let content = effective_content.as_deref().unwrap_or(&raw_content);
        let file_config = AppConfigFile::from_content(content, path)?;
        let needs_order_migration = file_config
            .short_term_memory
            .as_ref()
            .is_some_and(ShortTermMemoryFileConfig::needs_context_order_migration);
        let mut config = Self::runtime_defaults();
        config.application_config_path = path.display().to_string();
        config.apply_file_overrides(file_config)?;
        config.apply_env_overrides()?;
        config.ensure_profile_crypto_key(path)?;
        if needs_order_migration {
            config.migrate_context_order(path);
        }
        Ok(config)
    }

    /// Resolve effective memory settings without provisioning keys or writing files.
    pub(crate) fn effective_short_term_memory(
        content: &str,
        path: &Path,
    ) -> Result<crate::application::short_term_memory::ShortTermMemoryConfig, ConfigError> {
        let file_config = AppConfigFile::from_content(content, path)?;
        let mut config = Self::runtime_defaults();
        config.apply_file_overrides(file_config)?;
        config.apply_env_overrides()?;
        Ok(config.short_term_memory)
    }

    pub(crate) fn effective_mineru(
        content: &str,
        path: &Path,
    ) -> Result<super::MineruConfig, ConfigError> {
        let file_config = AppConfigFile::from_content(content, path)?;
        let mut config = Self::runtime_defaults();
        config.apply_file_overrides(file_config)?;
        config.apply_env_overrides()?;
        Ok(config.mineru)
    }
    pub fn validate_yaml(content: &str, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        Self::effective_config(content, path.as_ref()).map(|_| ())
    }

    /// Parse without provisioning keys or writing configuration files.
    pub(crate) fn effective_config(content: &str, path: &Path) -> Result<Self, ConfigError> {
        let path = path.as_ref();
        let file_config = AppConfigFile::from_content(content, path)?;
        let mut config = Self::runtime_defaults();
        config.application_config_path = path.display().to_string();
        config.apply_file_overrides(file_config)?;
        config.apply_env_overrides()?;
        config.socket_addr()?;
        Ok(config)
    }

    fn apply_file_overrides(&mut self, overrides: AppConfigFile) -> Result<(), ConfigError> {
        if let Some(value) = overrides.bind_address {
            self.bind_address = value;
        }
        if let Some(value) = overrides.port {
            self.port = value;
        }
        if let Some(value) = overrides.database_url {
            self.database_url = normalize_storage_path(value);
        }
        if let Some(value) = overrides.graph_storage_path {
            self.graph_storage_path = normalize_storage_path(value);
        }
        if let Some(value) = overrides.frontend_dist_dir {
            self.frontend_dist_dir = normalize_storage_path(value);
        }
        if let Some(value) = overrides.terminal_working_directory {
            self.terminal_working_directory = normalize_storage_path(value);
        }
        if let Some(value) = overrides.skills_registry_root {
            self.skills_registry_root = value;
        }
        if let Some(value) = overrides.resource {
            self.resource.apply_overrides(value)?;
        }
        if let Some(value) = overrides.system_agents {
            self.system_agents.apply_overrides(value);
        }
        if let Some(value) = overrides.remote_access {
            self.remote_access = value;
        }
        if let Some(value) = overrides.variable_crypto {
            self.variable_crypto.apply_overrides(value);
        }
        if let Some(value) = overrides.http_clients {
            self.http_clients.apply_overrides(value);
        }
        if let Some(value) = overrides.rag_retrieval {
            self.rag_retrieval = value;
        }
        self.rag_retrieval
            .validate()
            .map_err(|value| ConfigError::InvalidConfigValue {
                key: "ragRetrieval".into(),
                value,
            })?;
        if let Some(value) = overrides.model_invocation {
            self.model_invocation.apply_overrides(value);
        }
        self.model_invocation
            .validate()
            .map_err(|value| ConfigError::InvalidConfigValue {
                key: "modelInvocation".into(),
                value,
            })?;
        if let Some(value) = overrides.mineru {
            self.mineru.apply_overrides(value);
        }
        self.mineru
            .validate()
            .map_err(|value| ConfigError::InvalidConfigValue {
                key: "mineru".into(),
                value,
            })?;
        if let Some(value) = overrides.short_term_memory {
            self.short_term_memory.apply_overrides(value);
        }
        self.short_term_memory
            .context
            .providers
            .validate()
            .map_err(|value| ConfigError::InvalidConfigValue {
                key: "shortTermMemory.context.providers".into(),
                value,
            })?;
        if let Some(value) = overrides.event_bus {
            self.event_bus.apply_overrides(value);
        }
        if let Some(value) = overrides.navigation
            && let Some(max_depth) = value.max_depth
        {
            self.navigation.max_depth = max_depth;
        }
        if self.navigation.max_depth == 0 {
            return Err(ConfigError::InvalidConfigValue {
                key: "navigation.maxDepth".into(),
                value: "must be greater than zero".into(),
            });
        }
        Ok(())
    }

    /// Profile credentials are encrypted with a key owned by the backend.
    /// The desktop bootstrap deliberately starts a new profile with an empty
    /// key; provision it here and persist it next to that profile's database.
    /// No client-supplied key is accepted by the authorization API.
    fn ensure_profile_crypto_key(&mut self, path: &Path) -> Result<(), ConfigError> {
        if !self.variable_crypto.key_base64.trim().is_empty() {
            return Ok(());
        }

        let mut key = [0_u8; 16];
        rand::rng().fill_bytes(&mut key);
        let key_base64 = BASE64.encode(key);
        let content =
            fs::read_to_string(path).map_err(|source| ConfigError::ConfigFileReadFailed {
                path: path.display().to_string(),
                source,
            })?;
        let next_content = if content
            .lines()
            .any(|line| line.trim_start().starts_with("keyBase64:"))
        {
            content
                .lines()
                .map(|line| {
                    if line.trim_start().starts_with("keyBase64:") {
                        let indent = &line[..line.len() - line.trim_start().len()];
                        format!("{indent}keyBase64: {key_base64}")
                    } else {
                        line.to_owned()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n"
        } else {
            format!("{content}\nvariableCrypto:\n  keyBase64: {key_base64}\n")
        };
        fs::write(path, next_content).map_err(|source| ConfigError::ConfigFileReadFailed {
            path: path.display().to_string(),
            source,
        })?;
        self.variable_crypto.key_base64 = key_base64;
        Ok(())
    }

    fn migrate_context_order(&mut self, path: &Path) {
        file_short_term_memory::migrate_providers_to_v4(
            &mut self.short_term_memory.context.providers,
        );
        let upgraded_order = self.short_term_memory.context.providers.order.clone();
        let upgraded_shares = self.short_term_memory.context.providers.shares.clone();
        let Ok(content) = fs::read_to_string(path) else {
            return;
        };
        let Ok(mut doc) = serde_yaml::from_str::<serde_yaml::Value>(&content) else {
            return;
        };
        let Some(providers) = doc
            .get_mut("shortTermMemory")
            .and_then(|value| value.get_mut("context"))
            .and_then(|value| value.get_mut("providers"))
            .and_then(serde_yaml::Value::as_mapping_mut)
        else {
            return;
        };
        providers.insert(
            serde_yaml::Value::String("orderVersion".into()),
            serde_yaml::Value::Number(
                crate::application::short_term_memory::ContextProvidersConfig::CURRENT_ORDER_VERSION
                    .into(),
            ),
        );
        providers.insert(
            serde_yaml::Value::String("order".into()),
            serde_yaml::Value::Sequence(
                upgraded_order
                    .into_iter()
                    .map(serde_yaml::Value::String)
                    .collect(),
            ),
        );
        if providers.contains_key(serde_yaml::Value::String("shares".into())) {
            let mut shares_map = serde_yaml::Mapping::new();
            for (id, share) in upgraded_shares {
                shares_map.insert(
                    serde_yaml::Value::String(id),
                    serde_yaml::Value::Number(share.into()),
                );
            }
            providers.insert(
                serde_yaml::Value::String("shares".into()),
                serde_yaml::Value::Mapping(shares_map),
            );
        }
        if let Some(blocks_map) = providers
            .get_mut(serde_yaml::Value::String("dataBlocks".into()))
            .and_then(serde_yaml::Value::as_mapping_mut)
        {
            for legacy_id in file_short_term_memory::LEGACY_REMOVED_BLOCK_IDS {
                blocks_map.remove(serde_yaml::Value::String((*legacy_id).into()));
            }
            for (id, default_cfg) in &self.short_term_memory.context.providers.data_blocks {
                let key = serde_yaml::Value::String(id.clone());
                if !blocks_map.contains_key(&key) {
                    let mut entry = serde_yaml::Mapping::new();
                    entry.insert(
                        serde_yaml::Value::String("maxTokens".into()),
                        match default_cfg.max_tokens {
                            Some(cap) => serde_yaml::Value::Number(cap.into()),
                            None => serde_yaml::Value::Null,
                        },
                    );
                    entry.insert(
                        serde_yaml::Value::String("strategy".into()),
                        serde_yaml::Value::String("keep".into()),
                    );
                    blocks_map.insert(key, serde_yaml::Value::Mapping(entry));
                }
            }
        }
        let Ok(next_yaml) = serde_yaml::to_string(&doc) else {
            return;
        };
        let parent = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let write_result = (|| -> std::io::Result<()> {
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(next_yaml.as_bytes())?;
            file.persist(path).map_err(|error| error.error)?;
            restrict_config_permissions(path);
            Ok(())
        })();
        if let Err(error) = write_result {
            tracing::warn!(
                path = %path.display(),
                %error,
                "failed to persist migrated context provider order; using upgraded order in memory"
            );
        }
    }
}

impl HttpClientProfilesConfig {
    fn apply_overrides(&mut self, overrides: HttpClientProfilesFileConfig) {
        if let Some(profile) = overrides.default {
            self.default.apply_overrides(profile);
        }
        if let Some(profile) = overrides.model_inference {
            self.model_inference.apply_overrides(profile);
        }
        if let Some(profile) = overrides.runtime_control {
            self.runtime_control.apply_overrides(profile);
        }
        if let Some(profile) = overrides.document_parsing {
            self.document_parsing.apply_overrides(profile);
        }
    }
}

impl HttpClientProfileConfig {
    fn apply_overrides(&mut self, overrides: HttpClientProfileFileConfig) {
        if let Some(value) = overrides.connect_timeout_ms {
            self.connect_timeout_ms = value;
        }
        if let Some(value) = overrides.pool_idle_timeout_ms {
            self.pool_idle_timeout_ms = Some(value);
        }
        if let Some(value) = overrides.pool_max_idle_per_host {
            self.pool_max_idle_per_host = value;
        }
        if let Some(value) = overrides.tcp_keepalive_ms {
            self.tcp_keepalive_ms = Some(value);
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AppConfigFile {
    #[allow(dead_code)]
    config_version: Option<u32>,
    bind_address: Option<String>,
    port: Option<u16>,
    database_url: Option<String>,
    graph_storage_path: Option<String>,
    frontend_dist_dir: Option<String>,
    terminal_working_directory: Option<String>,
    skills_registry_root: Option<String>,
    resource: Option<ResourceFileConfig>,
    system_agents: Option<SystemAgentFileConfig>,
    remote_access: Option<RemoteAccessConfig>,
    variable_crypto: Option<variable_crypto::VariableCryptoFileConfig>,
    http_clients: Option<HttpClientProfilesFileConfig>,
    mineru: Option<MineruFileConfig>,
    model_invocation: Option<super::model_invocation::ModelInvocationFileConfig>,
    rag_retrieval: Option<crate::application::rag::RagRetrievalConfig>,
    short_term_memory: Option<ShortTermMemoryFileConfig>,
    event_bus: Option<EventBusFileConfig>,
    navigation: Option<NavigationFileConfig>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct NavigationFileConfig {
    max_depth: Option<usize>,
}

impl AppConfigFile {
    fn from_content(content: &str, path: &Path) -> Result<Self, ConfigError> {
        serde_yaml::from_str::<Self>(content).map_err(|source| ConfigError::ConfigFileInvalid {
            path: path.display().to_string(),
            source,
        })
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SystemAgentFileConfig {
    codex_command: Option<String>,
    opencode_command: Option<String>,
    dsh_command: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct HttpClientProfilesFileConfig {
    default: Option<HttpClientProfileFileConfig>,
    model_inference: Option<HttpClientProfileFileConfig>,
    runtime_control: Option<HttpClientProfileFileConfig>,
    document_parsing: Option<HttpClientProfileFileConfig>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct HttpClientProfileFileConfig {
    connect_timeout_ms: Option<u64>,
    pool_idle_timeout_ms: Option<u64>,
    pool_max_idle_per_host: Option<usize>,
    tcp_keepalive_ms: Option<u64>,
}

impl SystemAgentConfig {
    fn apply_overrides(&mut self, overrides: SystemAgentFileConfig) {
        if let Some(value) = overrides.codex_command {
            self.codex_command = value;
        }
        if let Some(value) = overrides.dsh_command {
            self.dsh_command = value;
        }
        if let Some(value) = overrides.opencode_command {
            self.opencode_command = value;
        }
    }
}
