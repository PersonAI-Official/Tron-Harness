mod capability_center;
mod error;
mod file;
mod model_invocation;
mod parsing;
mod paths;
mod percentage;
mod remote_access;
mod resource;
mod variable_crypto;

use std::net::SocketAddr;

use crate::{
    application::short_term_memory::ShortTermMemoryConfig, shared::event_bus::EventBusConfig,
};

pub(crate) use self::capability_center::is_forbidden_ip_host;
pub use self::capability_center::{
    CapabilityCenterConfig, DEFAULT_CAPABILITY_INDEX_TTL_SECONDS, DEFAULT_CAPABILITY_REGISTRY_URL,
    MAX_CAPABILITY_INDEX_TTL_SECONDS, MIN_CAPABILITY_INDEX_TTL_SECONDS, validate_mirror_base_url,
    validate_registry_url,
};
pub use self::error::ConfigError;
use self::parsing::env_port_override;
use self::paths::{
    default_application_config_path_from_home, default_database_url_from_home,
    default_graph_storage_path_from_home, default_resource_storage_root_from_home,
    default_skills_registry_root_from_home, env_database_url_override,
    env_graph_storage_path_override, normalize_storage_path,
};
pub use self::remote_access::RemoteAccessConfig;
pub use self::resource::{
    LocalResourceStorageProfile, ResourceConfig, ResourceLimits, ResourceStorageConfig,
    ResourceStorageProfile, S3ResourceStorageProfile,
};
pub use model_invocation::{
    EmbeddingInvocationConfig, ModelInvocationConfig, ModelInvocationTimeouts,
};
pub use variable_crypto::VariableCryptoConfig;

const DEFAULT_BIND_ADDRESS: &str = "127.0.0.1";
const DEFAULT_PORT: u16 = 8080;
const DEFAULT_FRONTEND_DIST_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/resources/frontend");
const DEFAULT_TERMINAL_DIRECTORY: &str = ".";
const DEFAULT_SYSTEM_AGENT_CODEX_COMMAND: &str = "codex";
const DEFAULT_SYSTEM_AGENT_OPENCODE_COMMAND: &str = "opencode";

const DEFAULT_HTTP_CONNECT_TIMEOUT_MS: u64 = 1_500;
const DEFAULT_HTTP_POOL_IDLE_TIMEOUT_MS: u64 = 90_000;
const DEFAULT_HTTP_POOL_MAX_IDLE_PER_HOST: usize = 32;
const DEFAULT_HTTP_TCP_KEEPALIVE_MS: u64 = 30_000;

#[derive(Clone, Debug, PartialEq)]
pub struct AppConfig {
    pub application_config_path: String,
    pub bind_address: String,
    pub port: u16,
    pub database_url: String,
    pub graph_storage_path: String,
    pub frontend_dist_dir: String,
    pub terminal_working_directory: String,
    pub skills_registry_root: String,
    pub resource: ResourceConfig,
    pub system_agents: SystemAgentConfig,
    pub variable_crypto: VariableCryptoConfig,
    pub http_clients: HttpClientProfilesConfig,
    pub model_invocation: ModelInvocationConfig,
    pub short_term_memory: ShortTermMemoryConfig,
    pub event_bus: EventBusConfig,
    pub navigation: NavigationConfig,
    pub remote_access: RemoteAccessConfig,
    pub capability_center: CapabilityCenterConfig,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NavigationConfig {
    pub max_depth: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpClientProfilesConfig {
    pub default: HttpClientProfileConfig,
    pub model_inference: HttpClientProfileConfig,
    pub runtime_control: HttpClientProfileConfig,
    pub document_parsing: HttpClientProfileConfig,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HttpClientProfileConfig {
    pub connect_timeout_ms: u64,
    pub pool_idle_timeout_ms: Option<u64>,
    pub pool_max_idle_per_host: usize,
    pub tcp_keepalive_ms: Option<u64>,
}

impl HttpClientProfilesConfig {
    pub fn default_profiles() -> Self {
        let default = HttpClientProfileConfig {
            connect_timeout_ms: DEFAULT_HTTP_CONNECT_TIMEOUT_MS,
            pool_idle_timeout_ms: Some(DEFAULT_HTTP_POOL_IDLE_TIMEOUT_MS),
            pool_max_idle_per_host: DEFAULT_HTTP_POOL_MAX_IDLE_PER_HOST,
            tcp_keepalive_ms: Some(DEFAULT_HTTP_TCP_KEEPALIVE_MS),
        };
        Self {
            default: default.clone(),
            model_inference: default.clone(),
            runtime_control: default.clone(),
            document_parsing: default,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemAgentConfig {
    pub codex_command: String,
    pub opencode_command: String,
    pub dsh_command: String,
}

impl AppConfig {
    /// Derive runtime paths from the configured roots without rewriting application.yaml.
    pub(crate) fn scope_to_profile(&mut self, id: &str) -> std::io::Result<()> {
        use std::path::Path;
        let scoped_file = |value: &str| -> std::io::Result<String> {
            let path = Path::new(value);
            let file = path.file_name().ok_or_else(|| std::io::Error::other("invalid storage path"))?;
            let dir = path.parent().unwrap_or(Path::new(".")).join("profiles").join(id);
            std::fs::create_dir_all(&dir)?;
            Ok(dir.join(file).display().to_string())
        };
        self.database_url = scoped_file(&self.database_url)?;
        self.graph_storage_path = scoped_file(&self.graph_storage_path)?;
        self.skills_registry_root = Path::new(&self.skills_registry_root).join(id).display().to_string();
        for storage in self.resource.storage.profiles.values_mut() {
            if let ResourceStorageProfile::Local(local) = storage {
                local.root = Path::new(&local.root).join(id).display().to_string();
            }
        }
        Ok(())
    }

    fn runtime_defaults() -> Self {
        Self {
            application_config_path: default_application_config_path_from_home(),
            bind_address: DEFAULT_BIND_ADDRESS.into(),
            port: DEFAULT_PORT,
            database_url: default_database_url_from_home(),
            graph_storage_path: default_graph_storage_path_from_home(),
            frontend_dist_dir: DEFAULT_FRONTEND_DIST_DIR.into(),
            terminal_working_directory: DEFAULT_TERMINAL_DIRECTORY.into(),
            skills_registry_root: default_skills_registry_root_from_home(),
            resource: ResourceConfig::with_default_root(default_resource_storage_root_from_home()),
            system_agents: SystemAgentConfig {
                codex_command: DEFAULT_SYSTEM_AGENT_CODEX_COMMAND.into(),
                opencode_command: DEFAULT_SYSTEM_AGENT_OPENCODE_COMMAND.into(),
                dsh_command: "dsh".into(),
            },
            variable_crypto: VariableCryptoConfig::default(),
            http_clients: HttpClientProfilesConfig::default_profiles(),
            model_invocation: ModelInvocationConfig::default(),
            short_term_memory: ShortTermMemoryConfig::default(),
            event_bus: EventBusConfig::default(),
            navigation: NavigationConfig { max_depth: 16 },
            remote_access: RemoteAccessConfig::default(),
            capability_center: CapabilityCenterConfig::default(),
        }
    }

    fn apply_env_overrides(&mut self) -> Result<(), ConfigError> {
        if let Some(value) = env_port_override()? {
            self.port = value;
        }
        if let Ok(value) = std::env::var("TRON_BACKEND_BIND_ADDRESS")
            && !value.trim().is_empty()
        {
            self.bind_address = value.trim().to_owned();
        }
        if let Some(value) = env_database_url_override() {
            self.database_url = value;
        }
        if let Some(value) = env_graph_storage_path_override() {
            self.graph_storage_path = value;
        }
        if let Ok(value) = std::env::var("TRON_BACKEND_FRONTEND_DIST_DIR")
            && !value.trim().is_empty()
        {
            self.frontend_dist_dir = normalize_storage_path(value);
        }
        if let Ok(value) = std::env::var("TRON_TERMINAL_WORKING_DIRECTORY")
            && !value.trim().is_empty()
        {
            self.terminal_working_directory = normalize_storage_path(value);
        }
        if let Ok(value) = std::env::var("TRON_CAPABILITY_REGISTRY_URL")
            && !value.trim().is_empty()
        {
            self.capability_center.registry_url = value.trim().to_owned();
        }
        if let Ok(value) = std::env::var("TRON_CAPABILITY_MIRROR_URL") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                self.capability_center.mirror_base_url =
                    trimmed.trim_end_matches('/').to_owned();
            }
        }
        self.capability_center
            .validate()
            .map_err(|value| ConfigError::InvalidConfigValue {
                key: "capabilityCenter".into(),
                value,
            })?;
        Ok(())
    }

    pub fn socket_addr(&self) -> Result<SocketAddr, ConfigError> {
        format!("{}:{}", self.bind_address, self.port)
            .parse()
            .map_err(|source| ConfigError::InvalidSocketAddr {
                bind_address: self.bind_address.clone(),
                port: self.port,
                source,
            })
    }

    /// Dedicated listener used by remote clients. The desktop listener stays on
    /// loopback so an FRP tunnel pointed at this port cannot bypass the token by
    /// connecting from 127.0.0.1.
    pub fn remote_access_listen_addr(&self) -> Result<Option<SocketAddr>, ConfigError> {
        if !self.remote_access.enabled {
            return Ok(None);
        }
        let bind_address = self.remote_access.listen_address().to_owned();
        let port = self.remote_access.listen_port(self.port);
        if port == self.port {
            return Err(ConfigError::InvalidConfigValue {
                key: "remoteAccess.port".into(),
                value: "must differ from the desktop listener port".into(),
            });
        }
        format!("{bind_address}:{port}")
            .parse()
            .map(Some)
            .map_err(|source| ConfigError::InvalidSocketAddr {
                bind_address,
                port,
                source,
            })
    }
}
