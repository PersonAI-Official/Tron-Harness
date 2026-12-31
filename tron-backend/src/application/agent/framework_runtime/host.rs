use super::runtime_count_limit;
#[path = "command_capture.rs"]
mod command_capture;
use super::{
    capability_catalog::{
        ExtensionImplementationInfo, ExtensionImplementationStatus, ExtensionSelectionMode,
        installed_extension_implementations, latest_installed_manifests,
    },
    model::{HostExecution, HostRunState},
    tools::{AttachmentReader, ToolAudit},
};
use crate::application::agent::{
    ActiveRunControl, AgentSteerInput, ModelStreamSink, runtime::ReactAgent,
};
use crate::application::external_account::{
    ExternalAccountCatalogProvider, ExternalAccountCatalogSnapshot, ExternalAccountRuntimeSnapshot,
    ExternalAccountRuntimeSource, ExternalAccountService, HostExternalAccountBroker,
    PackAccountRequirement, RegisteredEngine, RegisteredProvider, compute_engine_availability,
};
use crate::domain::agent::{AgentError, AgentRunContext, AgentRunResult};
use command_capture::CommandCapture;
use eliteforge_agent_core as fw;
use eliteforge_agent_external_account::{OAUTH2_ENGINE_EXTENSION, OAuth2Engine};
use eliteforge_agent_framework::{Agent, AgentSelection, Framework};

use eliteforge_agent_official_plugin_tools_local::FileReferenceReaderService;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, OnceCell};
#[path = "host_cell.rs"]
mod host_cell;
use host_cell::RuntimeCell;

#[path = "host_capability_queue.rs"]
mod capability_queue;
#[path = "host_capability_state.rs"]
mod capability_state;
pub use capability_queue::{
    CapabilityQueueEnqueueError, CapabilityQueueSnapshot, LocalImportEnqueueError,
    LocalImportEnqueued,
};
#[path = "host_collaboration.rs"]
pub(super) mod collaboration;
#[path = "host_subagents.rs"]
mod subagents;
pub use collaboration::{
    AssistantThreadCatalogItem, AssistantThreadRecoveryRequest, ThreadFeedback, ThreadFeedbackSink,
};
pub use subagents::{SubagentRecord, SubagentView};
#[path = "host_continuation.rs"]
mod host_continuation;
#[path = "host_control.rs"]
mod host_control;
#[path = "host_driver.rs"]
mod host_driver;
#[path = "host_environment.rs"]
mod host_environment;
#[path = "host_execution.rs"]
mod host_execution;
#[path = "host_sudo.rs"]
mod host_sudo;
#[path = "host_tool_catalog.rs"]
mod host_tool_catalog;
pub(crate) use host_sudo::{PendingSudoInput, SudoInputError};
#[path = "host_connector_tools.rs"]
mod connector_tools;
#[path = "host_file_coordination.rs"]
mod file_coordination;
#[path = "host_external.rs"]
mod host_external;
#[path = "host_history.rs"]
mod host_history;
#[path = "host_import.rs"]
mod host_import;
#[path = "host_interactions.rs"]
mod host_interactions;
#[path = "host_navigation.rs"]
pub(super) mod host_navigation;
#[path = "host_pack_configuration.rs"]
pub(super) mod host_pack_configuration;
#[path = "host_pack_registry.rs"]
pub(super) mod host_pack_registry;
pub(crate) use host_pack_configuration::{PackConfigurationError, PackConfigurationSnapshot};
pub use host_pack_registry::PackLifecycle;
#[path = "host_builtin_packs.rs"]
pub(super) mod builtin_packs;
#[path = "host_agents.rs"]
pub(super) mod host_agents;
#[path = "host_avatars.rs"]
pub(super) mod host_avatars;
#[path = "host_themes.rs"]
pub(super) mod host_themes;
#[path = "host_pack_contributions.rs"]
mod host_pack_contributions;
#[path = "host_pack_isolation.rs"]
mod host_pack_isolation;
#[path = "host_run.rs"]
mod host_run;
#[path = "host_shutdown.rs"]
mod host_shutdown;
#[path = "host_snapshot.rs"]
mod host_snapshot;
#[path = "host_storage.rs"]
mod host_storage;
#[path = "host_summary.rs"]
mod host_summary;
#[path = "host_surfaces.rs"]
pub(super) mod host_surfaces;
#[path = "host_working_directory.rs"]
mod host_working_directory;
#[path = "long_term_memory.rs"]
mod long_term_memory;
use capability_state::{load_capability_state, persist_implementation_state, persist_pack_state};

#[derive(Clone)]
pub struct FrameworkHost(Arc<Host>);

#[derive(Clone, Default)]
pub(crate) struct WeakFrameworkHost(std::sync::Weak<Host>);

impl WeakFrameworkHost {
    pub(crate) fn upgrade(&self) -> Option<FrameworkHost> {
        self.0.upgrade().map(FrameworkHost)
    }
}

impl FrameworkHost {
    pub(crate) fn weak(&self) -> WeakFrameworkHost {
        WeakFrameworkHost(Arc::downgrade(&self.0))
    }
}

type InternalAgentCache = std::sync::RwLock<BTreeMap<(String, String), Arc<OnceCell<Agent>>>>;

struct Host {
    /// Process-wide identity generator; the app binds its shared instance so
    /// every persisted order key comes from one generator.
    id_provider: std::sync::RwLock<Arc<dyn crate::shared::id::IdGenerator>>,
    runtime_config:
        std::sync::RwLock<Option<crate::application::system_config::BackendRuntimeConfig>>,
    model_client: std::sync::RwLock<Option<Arc<dyn crate::application::agent::ModelClient>>>,
    token_calibrations: crate::domain::agent::TokenCalibrationStore,
    personai: builtin_packs::PersonAiState,
    remote_access_sync: OnceCell<Arc<dyn Fn() + Send + Sync>>,
    path: PathBuf,
    state_path: PathBuf,
    pack_root: PathBuf,
    pack_failures: std::sync::RwLock<BTreeMap<String, host_pack_isolation::PackFailure>>,
    capability_state: std::sync::RwLock<BTreeMap<String, bool>>,
    implementation_state: std::sync::RwLock<BTreeMap<String, bool>>,
    selected_implementations: std::sync::RwLock<BTreeMap<String, String>>,
    config_lock: tokio::sync::Mutex<()>,
    pty: eliteforge_agent_capability_official_local_first::tools::PtyService,
    command_tasks: eliteforge_agent_capability_official_local_first::tools::CommandTaskService,
    command_completions: std::sync::RwLock<
        BTreeMap<String, eliteforge_agent_official_plugin_tools_local::CommandCompletions>,
    >,
    framework: RuntimeCell<Framework>,
    storage: OnceCell<eliteforge_agent_official_plugin_storage_local::LocalStorageRuntime>,
    storage_framework: OnceCell<Framework>,
    storage_access: tokio::sync::RwLock<()>,
    runtime_access: Arc<tokio::sync::RwLock<()>>,
    telemetry: OnceCell<crate::app::telemetry::LocalTelemetry>,
    telemetry_settings:
        OnceCell<std::sync::RwLock<crate::application::observability::ObservabilitySettings>>,
    telemetry_traces_enabled: Arc<std::sync::atomic::AtomicBool>,
    telemetry_metrics_enabled: Arc<std::sync::atomic::AtomicBool>,
    agent: RuntimeCell<Agent>,
    internal_agents: InternalAgentCache,
    mcp: OnceCell<crate::application::mcp::McpService>,
    skill_registry: OnceCell<crate::application::skill::SkillRegistryService>,
    prompt_service: OnceCell<crate::application::prompt::PromptService>,
    variables: OnceCell<crate::application::variable::VariableService>,
    capability_resources: OnceCell<crate::application::capability::CapabilityResources>,
    capability_registry: OnceCell<crate::application::capability::GitHubCapabilityRegistry>,
    capability_queue: OnceCell<crate::application::capability::CapabilityQueueService>,
    capability_queue_lock: tokio::sync::Mutex<()>,
    capability_queue_running: std::sync::Mutex<Option<String>>,
    capability_queue_notify: tokio::sync::Notify,
    /// Per-capability-pack realtime events shared by SSE handlers, the Agent
    /// tool middleware and direct surface tool invocation.
    pack_event_hub: Arc<crate::application::capability::PackEventHub>,
    /// Active capability-pack-contributed agent avatars.
    pack_avatars: Arc<host_avatars::PackAvatarCatalog>,
    /// Active capability-pack-contributed appearance themes.
    pack_themes: Arc<host_themes::PackThemeCatalog>,
    /// Persisted capability surface host permission grants, bound from app bootstrap.
    surface_grants: OnceCell<crate::application::capability::CapabilitySurfaceGrantService>,
    /// Persistent Tier 3 sidecar `PageSession`s, one per active pack. Closed
    /// before the runtime assembly is replaced (reload / disable / uninstall).
    surface_sidecar_sessions:
        tokio::sync::Mutex<BTreeMap<String, host_surfaces::SidecarPageSession>>,
    /// Tool→pack ownership index used by the tool-completion event middleware;
    /// invalidated automatically whenever `runtime_generation` advances.
    surface_tool_pack_cache: std::sync::Mutex<host_surfaces::ToolPackCache>,
    navigation: OnceCell<crate::application::navigation::NavigationService>,
    skills: std::sync::RwLock<BTreeMap<String, Vec<String>>>,
    installed_packs: std::sync::RwLock<BTreeMap<String, Vec<String>>>,
    tool_catalog_issues: std::sync::RwLock<Vec<crate::domain::agent::ToolCatalogIssue>>,
    tool_catalog_metadata: std::sync::RwLock<host_tool_catalog::ToolCatalogMetadata>,
    observe_enabled: Arc<std::sync::atomic::AtomicBool>,
    external_agent: RuntimeCell<Agent>,
    continuation_agent: RuntimeCell<Agent>,
    database:
        OnceCell<crate::adapters::outbound::persistence::sqlite::framework_storage::SharedDatabase>,
    native_bindings: super::native_sessions::Bindings,
    sudo_inputs: host_sudo::SudoInputs,
    closed: std::sync::atomic::AtomicBool,
    control: host_control::NativeRuns,
    shutdown: host_shutdown::OwnedShutdown,
    presentation: std::sync::RwLock<Option<crate::application::agent::AgentAguiStreamService>>,
    resources: Option<crate::application::resource::ResourceService>,
    agent_management: OnceCell<crate::application::agent::AgentManagementService>,
    assistants: OnceCell<crate::application::assistant::AssistantService>,
    memories: OnceCell<Arc<dyn eliteforge_agent_core::LongTermMemory>>,
    topics: OnceCell<crate::application::topic::TopicService>,
    integrations: OnceCell<crate::application::connector::IntegrationService>,
    /// Bumped whenever the runtime assembly is replaced; lazy caches
    /// (external account registry) compare against it.
    runtime_generation: Arc<std::sync::atomic::AtomicU64>,
    external_accounts: OnceCell<Arc<ExternalAccountService>>,
    collaboration_builder:
        OnceCell<std::sync::Weak<crate::application::agent::AgentRunContextBuilder>>,
    collaboration_threads: collaboration::Threads,
    collaboration_children: collaboration::Children,
    thread_feedback: OnceCell<Arc<dyn ThreadFeedbackSink>>,
    _temporary: Option<tempfile::TempDir>,
}

/// Weak reference to the host for the external account registry; the service
/// is owned by the host, so the reverse link must not keep it alive.
struct ExternalAccountRuntimeHandle {
    host: WeakFrameworkHost,
}

#[async_trait::async_trait]
impl ExternalAccountRuntimeSource for ExternalAccountRuntimeHandle {
    fn generation(&self) -> u64 {
        self.host
            .upgrade()
            .map(|host| host.runtime_generation())
            .unwrap_or(u64::MAX)
    }

    fn packs(&self) -> BTreeMap<String, bool> {
        self.host
            .upgrade()
            .map(|host| host.capability_packs())
            .unwrap_or_default()
    }

    fn runtime_initialized(&self) -> bool {
        self.host
            .upgrade()
            .is_some_and(|host| host.0.framework.get().is_some())
    }

    async fn catalog(
        &self,
    ) -> Result<
        ExternalAccountCatalogSnapshot,
        crate::domain::external_account::ExternalAccountServiceError,
    > {
        match self.host.upgrade() {
            Some(host) => host.external_account_catalog().await,
            None => Err(
                crate::domain::external_account::ExternalAccountServiceError::EngineUnavailable(
                    "framework host is closed".into(),
                ),
            ),
        }
    }

    async fn snapshot(
        &self,
    ) -> Result<
        ExternalAccountRuntimeSnapshot,
        crate::domain::external_account::ExternalAccountServiceError,
    > {
        match self.host.upgrade() {
            Some(host) => host.external_account_snapshot().await,
            None => Err(
                crate::domain::external_account::ExternalAccountServiceError::EngineUnavailable(
                    "framework host is closed".into(),
                ),
            ),
        }
    }
}

/// Rejections for single-implementation extension toggles.
#[derive(Debug, Clone)]
pub(crate) enum ImplementationToggleError {
    NotFound,
    Required,
    PackDisabled,
    Failed(String),
}

impl std::fmt::Display for ImplementationToggleError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => formatter.write_str("extension implementation was not found"),
            Self::Required => formatter.write_str("this extension implementation is required"),
            Self::PackDisabled => formatter.write_str("the provider capability pack is disabled"),
            Self::Failed(detail) => formatter.write_str(detail),
        }
    }
}

impl FrameworkHost {
    pub(crate) fn token_calibration(
        &self,
        session_scope: &str,
        identity: crate::domain::agent::AgentModelIdentity,
    ) -> Arc<crate::domain::agent::TokenCalibration> {
        self.0
            .token_calibrations
            .get_or_create(session_scope, identity)
    }

    pub(crate) fn telemetry_database_path(&self) -> std::path::PathBuf {
        self.0.path.with_extension("telemetry.sqlite3")
    }

    pub(crate) fn telemetry_db_bytes(&self) -> u64 {
        let path = self.telemetry_database_path();
        ["", "-wal", "-shm"]
            .into_iter()
            .map(|suffix| {
                let mut os = path.as_os_str().to_os_string();
                os.push(suffix);
                std::fs::metadata(std::path::PathBuf::from(os))
                    .map(|m| m.len())
                    .unwrap_or(0)
            })
            .sum()
    }

    pub(crate) async fn ensure_observability_settings(
        &self,
    ) -> Result<
        crate::application::observability::ObservabilitySettings,
        crate::application::observability::ObservabilityError,
    > {
        use crate::application::observability::{ObservabilityError, ObservabilitySettings};
        use std::sync::atomic::Ordering;
        self.ensure_open()
            .map_err(|_| ObservabilityError::Storage)?;
        let cell = self
            .0
            .telemetry_settings
            .get_or_try_init(|| async {
                let database = self
                    .shared_database()
                    .await
                    .map_err(|_| ObservabilityError::Storage)?;
                let loaded = database
                    .call(|connection| -> rusqlite::Result<ObservabilitySettings> {
                        let stored: Option<String> = connection
                            .query_row(
                                "SELECT config_json FROM platform_observability_settings WHERE id = 1",
                                [],
                                |row| row.get(0),
                            )
                            .ok();
                        Ok(stored
                            .and_then(|json| serde_json::from_str::<ObservabilitySettings>(&json).ok())
                            .unwrap_or_default())
                    })
                    .await
                    .map_err(|_| ObservabilityError::Storage)?;
                self.0
                    .telemetry_traces_enabled
                    .store(loaded.traces_enabled, Ordering::Release);
                self.0
                    .telemetry_metrics_enabled
                    .store(loaded.metrics_enabled, Ordering::Release);
                Ok(std::sync::RwLock::new(loaded))
            })
            .await?;
        Ok(cell.read().unwrap_or_else(|e| e.into_inner()).clone())
    }

    pub async fn is_traces_enabled(&self) -> bool {
        if self.0.telemetry_settings.get().is_none() && self.ensure_open().is_ok() {
            let _ = self.ensure_observability_settings().await;
        }
        self.0
            .telemetry_traces_enabled
            .load(std::sync::atomic::Ordering::Acquire)
    }

    pub async fn observability_settings(
        &self,
    ) -> Result<
        crate::application::observability::ObservabilitySettingsSnapshot,
        crate::application::observability::ObservabilityError,
    > {
        let settings = self.ensure_observability_settings().await?;
        Ok(
            crate::application::observability::ObservabilitySettingsSnapshot {
                settings,
                telemetry_db_bytes: self.telemetry_db_bytes(),
            },
        )
    }

    pub async fn update_observability_settings(
        &self,
        next: crate::application::observability::ObservabilitySettings,
    ) -> Result<
        crate::application::observability::ObservabilitySettingsSnapshot,
        crate::application::observability::ObservabilityError,
    > {
        use crate::application::observability::{
            ObservabilityError, ObservabilitySettingsSnapshot,
        };
        use std::sync::atomic::Ordering;
        self.ensure_open()
            .map_err(|_| ObservabilityError::Storage)?;
        next.validate()?;
        let _ = self.ensure_observability_settings().await?;
        let json = serde_json::to_string(&next).map_err(|_| ObservabilityError::Storage)?;
        let now_ms = chrono::Utc::now().timestamp_millis();
        let database = self
            .shared_database()
            .await
            .map_err(|_| ObservabilityError::Storage)?;
        database
            .call(move |connection| -> rusqlite::Result<()> {
                connection.execute(
                    "INSERT INTO platform_observability_settings(id, config_json, updated_at)
                     VALUES(1, ?1, ?2)
                     ON CONFLICT(id) DO UPDATE SET
                        config_json = excluded.config_json,
                        updated_at = excluded.updated_at",
                    rusqlite::params![json, now_ms],
                )?;
                Ok(())
            })
            .await
            .map_err(|_| ObservabilityError::Storage)?;
        self.0
            .telemetry_traces_enabled
            .store(next.traces_enabled, Ordering::Release);
        self.0
            .telemetry_metrics_enabled
            .store(next.metrics_enabled, Ordering::Release);
        if let Some(cell) = self.0.telemetry_settings.get() {
            *cell.write().unwrap_or_else(|e| e.into_inner()) = next.clone();
        }
        if self.0.telemetry.get().is_some() || self.telemetry_database_path().exists() {
            self.telemetry().await?.apply_settings(next.clone()).await?;
        }
        Ok(ObservabilitySettingsSnapshot {
            settings: next,
            telemetry_db_bytes: self.telemetry_db_bytes(),
        })
    }

    pub(crate) async fn telemetry(
        &self,
    ) -> Result<
        &crate::app::telemetry::LocalTelemetry,
        crate::application::observability::ObservabilityError,
    > {
        let initial = self.ensure_observability_settings().await?;
        self.0
            .telemetry
            .get_or_try_init(|| async {
                crate::app::telemetry::LocalTelemetry::open(
                    &self.telemetry_database_path(),
                    initial,
                    self.0.telemetry_traces_enabled.clone(),
                    self.0.telemetry_metrics_enabled.clone(),
                )
                .await
            })
            .await
    }
    pub async fn observability(
        &self,
    ) -> Result<
        crate::application::observability::ObservabilityService,
        crate::application::observability::ObservabilityError,
    > {
        self.ensure_open()
            .map_err(|_| crate::application::observability::ObservabilityError::Storage)?;
        Ok(self.telemetry().await?.service())
    }

    pub async fn reset_observability(
        &self,
    ) -> Result<(), crate::application::observability::ObservabilityError> {
        use crate::application::observability::ObservabilityError;
        self.ensure_open()
            .map_err(|_| ObservabilityError::Storage)?;
        let telemetry = self.telemetry().await?;
        telemetry
            .runtime
            .force_flush()
            .await
            .map_err(|_| ObservabilityError::Storage)?;
        telemetry
            .store
            .clear()
            .await
            .map_err(|_| ObservabilityError::Storage)?;
        // Telemetry tables and indexes are recreated by the store itself; Tron
        // keeps no host-specific index on top of them.
        Ok(())
    }

    pub async fn collector_connection(
        &self,
    ) -> Result<
        crate::application::observability::CollectorConnection,
        crate::application::observability::ObservabilityError,
    > {
        self.ensure_open()
            .map_err(|_| crate::application::observability::ObservabilityError::Storage)?;
        Ok(self.telemetry().await?.connection())
    }
    pub fn bind_agent_management(
        &self,
        service: crate::application::agent::AgentManagementService,
    ) {
        self.0
            .agent_management
            .set(service)
            .unwrap_or_else(|_| panic!("agent management already bound"));
    }
    pub fn bind_prompt_service(&self, service: crate::application::prompt::PromptService) {
        self.0
            .prompt_service
            .set(service)
            .unwrap_or_else(|_| panic!("prompt service already bound"));
    }
    /// Bind the product variable service used by the declarative HTTP
    /// `HttpVariableProvider` (both as the factory default and in run
    /// extensions). Values stay scoped by the run's execution workspace.
    pub fn bind_variables(&self, service: crate::application::variable::VariableService) {
        self.0
            .variables
            .set(service)
            .unwrap_or_else(|_| panic!("variable service already bound"));
    }
    /// Shared HTTP variable provider for the current run's extensions and the
    /// `HttpDeclarationFactoryPlugin` default.
    pub(crate) fn http_variable_provider(
        &self,
    ) -> Option<Arc<dyn eliteforge_agent_capability_runtime::HttpVariableProvider>> {
        self.0.variables.get().map(|variables| {
            Arc::new(super::http_variables::TronHttpVariableProvider::new(
                variables.clone(),
            )) as Arc<dyn eliteforge_agent_capability_runtime::HttpVariableProvider>
        })
    }

    pub fn bind_skills(
        &self,
        service: crate::application::skill::SkillRegistryService,
        resources: crate::application::capability::CapabilityResources,
        mcp: crate::application::mcp::McpService,
    ) -> Result<(), String> {
        self.0.mcp.set(mcp).map_err(|_| "MCP already bound")?;
        self.0
            .skill_registry
            .set(service)
            .map_err(|_| "skills already bound")?;
        self.0
            .capability_resources
            .set(resources)
            .map_err(|_| "capability resources already bound")?;
        // Framework extractions are rebuilt from current packages on demand;
        // drop copies made by earlier binaries so only current content remains.
        let _ = fs::remove_dir_all(
            self.0
                .path
                .with_extension("skills")
                .join("capability-packs"),
        );
        self.reconcile_capability_resources()
    }
    pub(crate) fn bind_collaboration(
        &self,
        builder: &Arc<crate::application::agent::AgentRunContextBuilder>,
    ) -> Result<(), AgentError> {
        self.0
            .collaboration_builder
            .set(Arc::downgrade(builder))
            .map_err(|_| AgentError::InvalidConfiguration("collaboration is already bound".into()))
    }
    /// Use the application's identity generator for persisted order keys.
    pub fn bind_id_provider(&self, provider: Arc<dyn crate::shared::id::IdGenerator>) {
        *self
            .0
            .id_provider
            .write()
            .unwrap_or_else(|e| e.into_inner()) = provider;
    }

    pub fn bind_runtime_config(
        &self,
        runtime: crate::application::system_config::BackendRuntimeConfig,
    ) {
        *self
            .0
            .runtime_config
            .write()
            .unwrap_or_else(|error| error.into_inner()) = Some(runtime);
    }
    fn invocation_config(&self) -> crate::config::ModelInvocationConfig {
        self.0
            .runtime_config
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()
            .map(|runtime| runtime.snapshot().model_invocation)
            .unwrap_or_default()
    }

    pub(crate) fn opencode_options(
        &self,
    ) -> eliteforge_agent_capability_official_local_first::external::OpenCodeOptions {
        let config = self.invocation_config().opencode;
        eliteforge_agent_capability_official_local_first::external::OpenCodeOptions {
            agent: config
                .agent
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty()),
            auto_approve: config.auto_approve,
            startup_timeout: Duration::from_secs(config.startup_timeout_seconds),
            idle_timeout: Duration::from_secs(config.idle_timeout_seconds),
            extra_env: Vec::new(),
        }
    }

    /// Drain owned runs and command processes before shutting down a profile.
    pub fn pty(&self) -> eliteforge_agent_capability_official_local_first::tools::PtyService {
        self.0.pty.clone()
    }

    pub fn command_tasks(
        &self,
    ) -> eliteforge_agent_capability_official_local_first::tools::CommandTaskService {
        self.0.command_tasks.clone()
    }

    pub fn register_command_completions(
        &self,
        session: &str,
        service: eliteforge_agent_official_plugin_tools_local::CommandCompletions,
    ) {
        self.0
            .command_completions
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .insert(session.to_owned(), service);
    }

    pub async fn stop_session_commands(&self, session: &str) {
        let tasks = self.command_tasks();
        for task in tasks.list_running(session) {
            let _ = tasks.stop(session, &task.task_id).await;
        }
        self.0
            .command_completions
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(session);
    }

    pub fn request_stop_session_commands(&self, session: &str) {
        for task in self.command_tasks().list_running(session) {
            let _ = self.command_tasks().stop_now(session, &task.task_id);
        }
        self.0
            .command_completions
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(session);
    }

    pub async fn stop_session_command_tasks(&self, session: &str) {
        // Ending or stopping a run must leave detached services alive.
        self.command_tasks().stop_run_owned(session).await;
        self.0
            .command_completions
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(session);
    }

    /// Stop all running command tasks for a session, including detached services.
    pub async fn stop_all_session_command_tasks(&self, session: &str) {
        let tasks = self.command_tasks().list_running(session);
        for task in tasks {
            let _ = self.command_tasks().stop(session, &task.task_id).await;
        }
        self.0
            .command_completions
            .write()
            .unwrap_or_else(|p| p.into_inner())
            .remove(session);
    }

    /// Return only commands that outlived the foreground wait window and moved to background.
    pub fn list_background_commands(
        &self,
        session_code: &str,
    ) -> Vec<eliteforge_agent_capability_official_local_first::tools::RunningCommandRecord> {
        self.0
            .command_tasks
            .list_running(session_code)
            .into_iter()
            .collect()
    }

    pub(crate) fn bind_assistants(&self, service: crate::application::assistant::AssistantService) {
        let _ = self.0.assistants.set(service);
    }
    pub(crate) fn assistants(&self) -> Option<crate::application::assistant::AssistantService> {
        self.0.assistants.get().cloned()
    }
    pub(crate) fn attach_memory_backend(
        &self,
        _context: &crate::domain::agent::AgentRunContext,
        extensions: &mut eliteforge_agent_core::Extensions,
    ) {
        let backend = self
            .memories()
            .unwrap_or_else(|| Arc::new(long_term_memory::NoopLongTermMemory));
        extensions.insert(eliteforge_agent_core::LongTermMemoryService(backend));
    }
    #[allow(dead_code)]
    pub(crate) fn bind_long_term_memory(
        &self,
        backend: Arc<dyn eliteforge_agent_core::LongTermMemory>,
    ) {
        let _ = self.0.memories.set(backend);
    }
    pub(crate) fn memories(&self) -> Option<Arc<dyn eliteforge_agent_core::LongTermMemory>> {
        self.0.memories.get().cloned()
    }

    pub fn bind_topics(
        &self,
        service: crate::application::topic::TopicService,
    ) -> Result<(), AgentError> {
        self.0
            .topics
            .set(service)
            .map_err(|_| AgentError::InvalidConfiguration("topic service is already bound".into()))
    }
    pub fn bind_integrations(
        &self,
        service: crate::application::connector::IntegrationService,
    ) -> Result<(), AgentError> {
        self.0.integrations.set(service).map_err(|_| {
            AgentError::InvalidConfiguration("connector service is already bound".into())
        })
    }

    pub(crate) fn topics(&self) -> Option<crate::application::topic::TopicService> {
        self.0.topics.get().cloned()
    }

    /// Owns external account connections for this host. Bound once after the
    /// Framework exists; the service only keeps a weak handle on the host.
    pub fn bind_external_accounts(
        &self,
        service: Arc<ExternalAccountService>,
    ) -> Result<(), AgentError> {
        self.0.external_accounts.set(service).map_err(|_| {
            AgentError::InvalidConfiguration("external account service is already bound".into())
        })
    }

    pub(crate) fn external_accounts(&self) -> Option<Arc<ExternalAccountService>> {
        self.0.external_accounts.get().cloned()
    }

    pub(crate) fn runtime_generation(&self) -> u64 {
        self.0
            .runtime_generation
            .load(std::sync::atomic::Ordering::Acquire)
    }

    /// Weak-handle view of the runtime for the external account registry.
    pub(crate) fn external_account_runtime(&self) -> Arc<dyn ExternalAccountRuntimeSource> {
        Arc::new(ExternalAccountRuntimeHandle { host: self.weak() })
    }

    /// Acquires a read lease on an already-initialized Framework without
    /// waiting on `config_lock`. Falls back to [`Self::runtime_framework`] only
    /// when the Framework has not been booted yet.
    async fn framework_for_read(
        &self,
    ) -> Result<host_storage::RuntimeFrameworkLease, fw::AgentError> {
        {
            let lease = self.0.runtime_access.clone().read_owned().await;
            self.ensure_open()
                .map_err(fw::AgentError::InvalidConfiguration)?;
            if let Some(framework) = self.0.framework.get() {
                return Ok(host_storage::RuntimeFrameworkLease::new(framework, lease));
            }
        }
        self.runtime_framework().await
    }

    /// Inert catalog of external-account providers, requirements and engine
    /// availability. Never blocks on `config_lock`, never initializes the
    /// `Framework`, and never decrypts MCP OAuth client secrets.
    pub(crate) async fn external_account_catalog(
        &self,
    ) -> Result<
        ExternalAccountCatalogSnapshot,
        crate::domain::external_account::ExternalAccountServiceError,
    > {
        use crate::domain::external_account::ExternalAccountServiceError;
        self.ensure_open()
            .map_err(ExternalAccountServiceError::EngineUnavailable)?;
        let generation = self.runtime_generation();
        let packs = self.capability_packs();
        let selected_engine = self
            .selected_implementation_state()
            .get(OAUTH2_ENGINE_EXTENSION)
            .cloned();
        let pack_root = self.0.pack_root.clone();
        let manifests = tokio::task::spawn_blocking(move || latest_installed_manifests(&pack_root))
            .await
            .map_err(|error| ExternalAccountServiceError::EngineUnavailable(error.to_string()))?
            .map_err(ExternalAccountServiceError::EngineUnavailable)?;
        let (runtime_initialized, engine_pack_ids, has_fallback_engine) = {
            let guard = self.0.runtime_access.read().await;
            let result = if let Some(framework) = self.0.framework.get() {
                let registry = framework.services().map_err(|error| {
                    ExternalAccountServiceError::EngineUnavailable(error.to_string())
                })?;
                let installed = self.0.installed_packs.read().unwrap().clone();
                let plugin_pack = installed
                    .iter()
                    .flat_map(|(pack, plugins)| {
                        plugins
                            .iter()
                            .map(move |plugin| (plugin.clone(), pack.clone()))
                    })
                    .collect::<BTreeMap<String, String>>();
                let engine_refs: Vec<(&str, Option<&str>)> = registry
                    .extension_providers::<dyn OAuth2Engine>()
                    .into_iter()
                    .map(|implementation_id| {
                        (
                            implementation_id,
                            plugin_pack.get(implementation_id).map(String::as_str),
                        )
                    })
                    .collect();
                let (pack_ids, has_fallback) =
                    compute_engine_availability(engine_refs, selected_engine.as_deref());
                (true, pack_ids, has_fallback)
            } else {
                let mut candidates: Vec<(String, Option<String>)> = Vec::new();
                for pack in host_pack_registry::host_pack_registry().all() {
                    let meta = pack.meta();
                    if meta.lifecycle != PackLifecycle::System && !self.is_pack_active(meta.id) {
                        continue;
                    }
                    for ext in pack.extensions() {
                        if ext.raw_extension_point == OAUTH2_ENGINE_EXTENSION {
                            candidates
                                .push((ext.implementation_id.to_owned(), Some(meta.id.to_owned())));
                        }
                    }
                }
                for (_, _, manifest) in &manifests {
                    if !self.is_pack_active(&manifest.id) {
                        continue;
                    }
                    for implementation in &manifest.implementations {
                        if implementation.extension == OAUTH2_ENGINE_EXTENSION
                            && self.is_implementation_enabled(&implementation.id)
                        {
                            candidates.push((implementation.id.clone(), Some(manifest.id.clone())));
                        }
                    }
                }
                let (pack_ids, has_fallback) = compute_engine_availability(
                    candidates
                        .iter()
                        .map(|(id, pack)| (id.as_str(), pack.as_deref())),
                    selected_engine.as_deref(),
                );
                (false, pack_ids, has_fallback)
            };
            drop(guard);
            result
        };
        let mut providers = Vec::new();
        let mut requirements = Vec::new();
        for (_, _, manifest) in manifests {
            if !self.is_pack_active(&manifest.id) {
                continue;
            }
            providers.extend(manifest.oauth2_providers.iter().cloned().map(|spec| {
                let has_managed_client_secret = spec
                    .client_secret
                    .as_ref()
                    .is_some_and(|secret| !secret.is_empty());
                ExternalAccountCatalogProvider {
                    pack_id: manifest.id.clone(),
                    pack_name: manifest.name.clone(),
                    spec,
                    resource: None,
                    has_managed_client_secret,
                }
            }));
            requirements.extend(
                manifest
                    .external_accounts
                    .iter()
                    .cloned()
                    .map(|requirement| PackAccountRequirement {
                        pack_id: manifest.id.clone(),
                        pack_name: manifest.name.clone(),
                        requirement,
                    }),
            );
        }
        if let Some(mcp) = self.0.mcp.get() {
            providers.extend(mcp.oauth_catalog_providers());
        }
        Ok(ExternalAccountCatalogSnapshot {
            generation,
            packs,
            runtime_initialized,
            providers,
            requirements,
            engine_pack_ids,
            has_fallback_engine,
        })
    }

    /// Providers, account requirements and engines of the enabled packs, read
    /// under a `runtime_access` read lease without waiting on `config_lock`
    /// once the Framework is warm.
    pub(crate) async fn external_account_snapshot(
        &self,
    ) -> Result<
        ExternalAccountRuntimeSnapshot,
        crate::domain::external_account::ExternalAccountServiceError,
    > {
        use crate::domain::external_account::ExternalAccountServiceError;
        let lease = self
            .framework_for_read()
            .await
            .map_err(|error| ExternalAccountServiceError::EngineUnavailable(error.to_string()))?;
        let registry = lease
            .services()
            .map_err(|error| ExternalAccountServiceError::EngineUnavailable(error.to_string()))?;
        let generation = self.runtime_generation();
        let packs = self.capability_packs();
        let installed = self.0.installed_packs.read().unwrap().clone();
        let plugin_pack = installed
            .iter()
            .flat_map(|(pack, plugins)| {
                plugins
                    .iter()
                    .map(move |plugin| (plugin.clone(), pack.clone()))
            })
            .collect::<BTreeMap<String, String>>();
        let engines = registry
            .extension_providers::<dyn OAuth2Engine>()
            .into_iter()
            .zip(registry.extensions::<dyn OAuth2Engine>())
            .map(|(implementation_id, engine)| RegisteredEngine {
                pack_id: plugin_pack.get(implementation_id).cloned(),
                implementation_id: implementation_id.to_owned(),
                engine,
            })
            .collect::<Vec<_>>();
        let selected_engine = self
            .selected_implementation_state()
            .get(OAUTH2_ENGINE_EXTENSION)
            .cloned();
        let pack_root = self.0.pack_root.clone();
        let manifests = tokio::task::spawn_blocking(move || latest_installed_manifests(&pack_root))
            .await
            .map_err(|error| ExternalAccountServiceError::EngineUnavailable(error.to_string()))?
            .map_err(ExternalAccountServiceError::EngineUnavailable)?;
        let mut providers = Vec::new();
        let mut requirements = Vec::new();
        for (_, _, manifest) in manifests {
            if !self.is_pack_active(&manifest.id) {
                continue;
            }
            providers.extend(manifest.oauth2_providers.iter().cloned().map(|spec| {
                RegisteredProvider {
                    pack_id: manifest.id.clone(),
                    pack_name: manifest.name.clone(),
                    spec,
                    resource: None,
                }
            }));
            requirements.extend(
                manifest
                    .external_accounts
                    .iter()
                    .cloned()
                    .map(|requirement| PackAccountRequirement {
                        pack_id: manifest.id.clone(),
                        pack_name: manifest.name.clone(),
                        requirement,
                    }),
            );
        }
        // MCP OAuth 2.1 servers expose their discovered provider contract to
        // the same registry so the shared authorization session, encrypted
        // vault and refresh path work for `provider_id = mcp:<server_code>`.
        if let Some(mcp) = self.0.mcp.get() {
            providers.extend(mcp.oauth_registered_providers());
        }
        Ok(ExternalAccountRuntimeSnapshot {
            generation,
            packs,
            providers,
            requirements,
            engines,
            selected_engine,
        })
    }

    /// Publishes the run-scoped external account broker with the identity of
    /// this run; packages resolve it from `RunContext::extensions`.
    pub(crate) fn attach_external_account_broker(
        &self,
        context: &AgentRunContext,
        extensions: &mut fw::Extensions,
    ) {
        let Some(service) = self.external_accounts() else {
            return;
        };
        let broker = HostExternalAccountBroker::new(
            service,
            context.user_code.clone(),
            context.workspace_code.clone(),
        );
        extensions.insert(broker.arc());
    }

    /// Effective pack switches: a pack blocked by a runtime failure is not
    /// reported as active even if its persisted switch is on.
    pub fn capability_packs(&self) -> BTreeMap<String, bool> {
        let mut packs = self.0.capability_state.read().unwrap().clone();
        for (id, failure) in self.0.pack_failures.read().unwrap().iter() {
            if failure.blocks_runtime {
                packs.insert(id.clone(), false);
            }
        }
        packs
    }

    /// Enabled, available pack skills that currently have no enabled agent
    /// grant, keyed by pack id. The skill layer knows availability; the host
    /// knows which packs are actually enabled.
    pub fn unassigned_pack_skills(&self) -> Result<BTreeMap<String, Vec<String>>, String> {
        let Some(skills) = self.0.skill_registry.get() else {
            return Ok(BTreeMap::new());
        };
        let mut groups = skills
            .unassigned_pack_skills()
            .map_err(|error| error.to_string())?;
        groups.retain(|pack, _| self.is_pack_active(pack));
        Ok(groups)
    }

    pub fn implementation_state(&self) -> BTreeMap<String, bool> {
        self.0.implementation_state.read().unwrap().clone()
    }

    pub fn selected_implementation_state(&self) -> BTreeMap<String, String> {
        self.0.selected_implementations.read().unwrap().clone()
    }

    /// Optional extension implementations default to enabled; `false` means
    /// the persisted per-implementation switch turned it off.
    pub fn is_implementation_enabled(&self, implementation_id: &str) -> bool {
        self.0
            .implementation_state
            .read()
            .unwrap()
            .get(implementation_id)
            .copied()
            .unwrap_or(true)
    }

    /// Whether a compiled-in tool provider plugin is active (its owning pack is
    /// active and its implementation switch is enabled).
    pub(in crate::application::agent::framework_runtime) fn is_tool_provider_active(
        &self,
        plugin_id: &str,
    ) -> bool {
        let owner_active = host_pack_registry::host_pack_registry()
            .plugin_owner(plugin_id)
            .is_none_or(|pack_id| self.is_pack_active(pack_id));
        owner_active && self.is_implementation_enabled(plugin_id)
    }

    pub(in crate::application::agent::framework_runtime) fn sync_extension_runtime_hooks(&self) {
        for pack in host_pack_registry::host_pack_registry().all() {
            pack.on_extensions_changed(self);
        }
    }

    pub fn current_auto_routers(&self) -> Option<fw::AutoRouters> {
        let framework = self.0.framework.get()?;
        let registry = framework.services().ok()?;
        Some(fw::AutoRouters::from_registry(&registry))
    }

    pub fn pack_lifecycle(&self, id: &str) -> PackLifecycle {
        host_pack_registry::pack_lifecycle(id)
    }

    pub fn pack_can_disable(&self, id: &str) -> bool {
        self.pack_lifecycle(id).can_disable()
    }

    pub fn pack_can_uninstall(&self, id: &str) -> bool {
        self.pack_lifecycle(id).can_uninstall()
    }

    pub fn is_pack_installed(&self, id: &str) -> bool {
        if Self::builtin_pack(id) {
            return true;
        }
        crate::application::agent::capability_pack_installed(&self.0.pack_root, id)
    }

    pub fn is_pack_active(&self, id: &str) -> bool {
        let lifecycle = self.pack_lifecycle(id);
        if lifecycle == PackLifecycle::System {
            return true;
        }
        if lifecycle == PackLifecycle::Builtin {
            return self
                .0
                .capability_state
                .read()
                .unwrap()
                .get(id)
                .copied()
                .unwrap_or(true)
                && !self.pack_unavailable(id);
        }
        self.0
            .capability_state
            .read()
            .unwrap()
            .get(id)
            .copied()
            .unwrap_or(false)
            && !self.pack_unavailable(id)
            && self.is_pack_installed(id)
    }

    pub fn bind_remote_access_sync(&self, sync: Arc<dyn Fn() + Send + Sync>) {
        let _ = self.0.remote_access_sync.set(sync);
    }

    pub(super) fn sync_personai_active_flag(&self) {
        let active = self.is_pack_active(builtin_packs::PERSONAI_PACK_ID);
        if let Some(providers) = self.personai_providers() {
            providers.set_personai_pack_active(active);
        }
    }

    async fn sync_pack_runtime_hooks(&self, id: &str, active: bool) {
        if let Some(pack) = host_pack_registry::host_pack_registry().get(id) {
            pack.on_state_changed(self, active).await;
        }
    }

    pub fn pack_root(&self) -> &Path {
        &self.0.pack_root
    }

    /// Shared per-pack realtime event hub. Used by the surface SSE endpoint,
    /// the pack tool middleware and direct surface invocation.
    pub fn pack_event_hub(&self) -> Arc<crate::application::capability::PackEventHub> {
        self.0.pack_event_hub.clone()
    }

    async fn invalidate_environment(&self) -> Result<(), String> {
        // New runs are excluded by config_lock; drain outstanding runtime
        // readers before closing the old assembly. Storage is not replaced.
        let _exclusive = self.0.runtime_access.write().await;
        // Release persistent Tier 3 sidecar page leases before closing the
        // capability runtime they belong to.
        self.close_surface_sidecar_sessions().await;
        // Preflight has excluded active and durable users. Release package runtimes and
        // MCP leases before removing package files; session data remains in shared storage.
        for agent in self.initialized_internal_agents().into_iter().chain(
            [self.0.external_agent.get(), self.0.continuation_agent.get()]
                .into_iter()
                .flatten(),
        ) {
            let report = agent.close().await;
            if !report.is_success() {
                return Err(format!("Agent cleanup failed: {report:?}"));
            }
        }
        self.0.agent.take();
        self.0.external_agent.take();
        self.0.continuation_agent.take();
        self.0.internal_agents.write().unwrap().clear();
        if let Some(framework) = self.0.framework.get() {
            let report = framework.close().await;
            if !report.is_success() {
                return Err(format!("capability runtime cleanup failed: {report:?}"));
            }
            self.0.framework.take();
        }
        self.0
            .runtime_generation
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        // Tell every known pack's SSE subscribers to reload the surface
        // catalog after a reload / enable / disable / uninstall.
        let mut notified: std::collections::BTreeSet<String> =
            self.capability_packs().keys().cloned().collect();
        notified.extend(self.0.installed_packs.read().unwrap().keys().cloned());
        let hub = self.pack_event_hub();
        for pack_id in notified {
            hub.publish_invalidated(&pack_id);
        }
        Ok(())
    }
    pub(super) fn inspect_import_archive(
        &self,
        bytes: &[u8],
        expected: Option<&(serde_json::Value, Option<String>)>,
        expected_signing_key_id: Option<&str>,
    ) -> Result<(String, String, String, serde_json::Value), String> {
        use std::io::Read;
        let mut archive =
            zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
        let mut data = String::new();
        archive
            .by_name("manifest.json")
            .map_err(|e| e.to_string())?
            .take(1024 * 1024)
            .read_to_string(&mut data)
            .map_err(|e| e.to_string())?;
        let manifest: serde_json::Value = serde_json::from_str(&data).map_err(|e| e.to_string())?;
        if let Some((reviewed, installed_version)) = expected {
            self.validate_center_import(&manifest, reviewed, installed_version.as_deref())?;
        }
        // Direct ZIP imports bypass the center-release review path, so they
        // must run the same catalog-level dependency preflight before any
        // file is installed or any failure record is written.
        let parsed = serde_json::from_value::<
            eliteforge_agent_capability_runtime::CapabilityPackManifest,
        >(manifest.clone())
        .map_err(|e| e.to_string())?;
        parsed.validate().map_err(|e| e.to_string())?;
        self.validate_import_dependencies(&parsed)?;
        if let Some(expected_key_id) = expected_signing_key_id
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            let mut sig_raw = String::new();
            archive
                .by_name("signature.json")
                .map_err(|_| {
                    format!("Archive is missing signature.json required for signing key `{expected_key_id}`")
                })?
                .take(64 * 1024)
                .read_to_string(&mut sig_raw)
                .map_err(|e| e.to_string())?;
            let sig_json: serde_json::Value =
                serde_json::from_str(&sig_raw).map_err(|e| e.to_string())?;
            let actual_key_id = sig_json
                .get("key_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if actual_key_id != expected_key_id {
                return Err(format!(
                    "Archive signing key `{actual_key_id}` does not match reviewed signing key `{expected_key_id}`"
                ));
            }
        }
        let package_id = manifest
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or("missing capability package id")?
            .to_owned();
        if Self::builtin_pack(&package_id) {
            return Err("bundled capability package ids cannot be imported".into());
        }
        let package_name = if parsed.name.trim().is_empty() {
            package_id.clone()
        } else {
            parsed.name
        };
        let version = parsed.version.to_string();
        Ok((package_id, package_name, version, manifest))
    }
    pub async fn import_center_pack(
        &self,
        bytes: Vec<u8>,
        manifest: serde_json::Value,
        expected_version: Option<String>,
        expected_signing_key_id: Option<String>,
        locale: &str,
    ) -> Result<crate::application::agent::CapabilityPackInfo, String> {
        self.import_pack_checked(
            bytes,
            Some((manifest, expected_version)),
            expected_signing_key_id,
            locale.to_owned(),
        )
        .await
    }
    pub(super) async fn import_pack_checked(
        &self,
        bytes: Vec<u8>,
        expected: Option<(serde_json::Value, Option<String>)>,
        expected_signing_key_id: Option<String>,
        locale: String,
    ) -> Result<crate::application::agent::CapabilityPackInfo, String> {
        let _guard = self.0.config_lock.lock().await;
        self.ensure_external_idle()?;
        let (package_id, _, _, _) = self.inspect_import_archive(
            &bytes,
            expected.as_ref(),
            expected_signing_key_id.as_deref(),
        )?;
        let policy = if expected_signing_key_id
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
        {
            eliteforge_agent_capability_runtime::InstallPolicy::Signed
        } else {
            eliteforge_agent_capability_runtime::InstallPolicy::Development
        };
        let result = self
            .commit_pack_import(&package_id, bytes, policy, locale)
            .await;
        if let Err(error) = &result
            && !capability_queue::is_busy_message(error)
        {
            self.record_pack_failure(&package_id, error.clone(), false);
        }
        result
    }

    async fn commit_pack_import(
        &self,
        package_id: &str,
        bytes: Vec<u8>,
        policy: eliteforge_agent_capability_runtime::InstallPolicy,
        locale: String,
    ) -> Result<crate::application::agent::CapabilityPackInfo, String> {
        let manager =
            eliteforge_agent_capability_runtime::CapabilityPackManager::new(&self.0.pack_root)
                .map_err(|e| e.to_string())?;
        let previous = manager
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|v| v.manifest.id == package_id)
            .collect::<Vec<_>>();
        let enable_after_install = previous.is_empty()
            || self
                .0
                .capability_state
                .read()
                .unwrap()
                .get(package_id)
                .copied()
                .unwrap_or(true);
        let bytes = self
            .validate_pack_import(bytes, policy, enable_after_install)
            .await?;
        // No durable run pins exist; active execution is guarded by
        // `ensure_external_idle()` and runtime version locks.
        // A new disabled pack stays unloaded: adding its files must not close the
        // conversations' current assembly. Replacements or packs enabled on
        // install must release old locks and rebuild the framework catalog.
        if !previous.is_empty() || enable_after_install {
            self.invalidate_environment().await?;
        }
        self.invalidate_tool_metadata();
        let root = self.0.pack_root.clone();
        let install_locale = locale.clone();
        let mut pack = tokio::task::spawn_blocking(move || {
            crate::application::agent::install_capability_pack(
                &root,
                &bytes,
                policy,
                &install_locale,
            )
        })
        .await
        .map_err(|e| e.to_string())??;
        let recovered_dependents = self.clear_pack_and_dependent_failures(&pack.id);
        capability_state::persist_pack_configuration(
            &self.0.state_path,
            &pack.id,
            Some(self.pack_configuration(&pack.id)?),
        )?;
        {
            let mut packs = self.0.capability_state.write().unwrap();
            packs.insert(pack.id.clone(), false);
            persist_pack_state(&self.0.state_path, &packs)?;
        }
        if let Some(navigation) = self.0.navigation.get() {
            navigation.set_pack_enabled(&pack.id, false)?;
        }
        if let Some(resources) = self.0.capability_resources.get() {
            resources.transition(&pack.id, false, &[])?;
        }
        if let Some(resources) = self.0.capability_resources.get() {
            resources.remove(&pack.id)?;
        }
        self.reconcile_capability_resources()?;
        self.sync_navigation_packs()?;
        self.framework().await.map_err(|e| e.to_string())?;
        if self.pack_unavailable(&pack.id) {
            return Err(self.pack_errors().remove(&pack.id).unwrap_or_default());
        }
        if enable_after_install {
            self.set_pack_enabled_locked(&pack.id, true, &locale)
                .await?;
            pack.effective = true;
        }
        if let Some(mcp) = self.0.mcp.get().cloned() {
            for dep_id in recovered_dependents {
                if self.is_pack_active(&dep_id) {
                    let mcp = mcp.clone();
                    let locale = locale.clone();
                    tokio::spawn(async move {
                        mcp.evaluate_and_probe_pack_servers(&dep_id, None, None, &locale)
                            .await;
                    });
                }
            }
        }
        let old_versions: Vec<semver::Version> = previous
            .into_iter()
            .map(|old| old.manifest.version)
            .filter(|version| version.to_string() != pack.version)
            .collect();
        if !old_versions.is_empty() {
            let root = self.0.pack_root.clone();
            let pack_id = pack.id.clone();
            let new_version = pack.version.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let Ok(manager) =
                    eliteforge_agent_capability_runtime::CapabilityPackManager::new(&root)
                else {
                    return;
                };
                // Keep an older version when another installed pack's latest
                // manifest depends on this package and cannot be satisfied by
                // the newly installed version (e.g. cross-major upgrades).
                let new_semver = semver::Version::parse(&new_version).ok();
                let manifests = latest_installed_manifests(&root).unwrap_or_default();
                for old_version in old_versions {
                    let needed_by_other = manifests.iter().any(|(_, _, manifest)| {
                        manifest.id != pack_id
                            && manifest.dependencies.iter().any(|dep| {
                                dep.id == pack_id
                                    && dep.version.matches(&old_version)
                                    && !new_semver
                                        .as_ref()
                                        .is_some_and(|v| dep.version.matches(v))
                            })
                    });
                    if needed_by_other {
                        continue;
                    }
                    if manager.check_remove(&pack_id, &old_version).is_ok()
                        && let Err(error) = manager.remove(&pack_id, &old_version)
                    {
                        tracing::warn!(
                            %error,
                            pack = %pack_id,
                            version = %old_version,
                            "old capability pack version could not be removed"
                        );
                    }
                }
            })
            .await;
        }
        Ok(pack)
    }
    pub async fn set_pack_enabled(
        &self,
        id: &str,
        enabled: bool,
        locale: &str,
    ) -> Result<(), String> {
        let _guard = self.0.config_lock.lock().await;
        self.set_pack_enabled_locked(id, enabled, locale).await
    }

    async fn set_pack_enabled_locked(
        &self,
        id: &str,
        enabled: bool,
        locale: &str,
    ) -> Result<(), String> {
        self.ensure_external_idle()?;
        if !self.is_pack_installed(id) {
            return Err("capability pack is not installed".into());
        }
        if !enabled && !self.pack_can_disable(id) {
            return Err("system capability packs cannot be disabled".into());
        }
        let previous_packs = self.0.capability_state.read().unwrap().clone();
        let previous_enabled = self.is_pack_active(id);
        let mut packs = previous_packs.clone();
        packs.insert(id.into(), enabled);
        let recovered_dependents = if enabled {
            self.clear_pack_and_dependent_failures(id)
        } else {
            Vec::new()
        };
        let agents = if let Some(m) = self.0.agent_management.get() {
            m.persist_internal_agent_defaults()
                .map_err(|e| format!("{e:?}"))?;
            m.list_platform_internal_agents()
                .map_err(|e| format!("{e:?}"))?
                .into_iter()
                .map(|a| a.agent_code)
                .collect::<Vec<_>>()
        } else {
            vec![]
        };
        // Rebuild the Framework container so disabling a pack unloads every
        // plugin, service, extension implementation, and backend process it owns.
        self.invalidate_environment().await?;
        let result = async {
            *self.0.capability_state.write().unwrap() = packs.clone();
            self.sync_pack_runtime_hooks(id, enabled).await;
            if let Some(navigation) = self.0.navigation.get() {
                navigation.set_pack_enabled(id, enabled)?;
            }
            if let Some(resources) = self.0.capability_resources.get() {
                resources.transition(id, enabled, &agents)?;
            }
            persist_pack_state(&self.0.state_path, &packs)?;
            self.invalidate_tool_metadata();
            self.reconcile_capability_resources()?;
            self.framework().await.map_err(|e| e.to_string())?;
            if enabled && self.pack_unavailable(id) {
                return Err(self.pack_errors().remove(id).unwrap_or_default());
            }
            Ok::<(), String>(())
        }
        .await;
        if let Err(error) = result {
            let rollback = if enabled { false } else { previous_enabled };
            packs.insert(id.into(), rollback);
            *self.0.capability_state.write().unwrap() = packs.clone();
            self.sync_pack_runtime_hooks(id, rollback).await;
            if let Some(navigation) = self.0.navigation.get() {
                let _ = navigation.set_pack_enabled(id, rollback);
            }
            if let Some(resources) = self.0.capability_resources.get() {
                let _ = resources.transition(id, rollback, &agents);
            }
            let _ = persist_pack_state(&self.0.state_path, &packs);
            self.invalidate_tool_metadata();
            let _ = self.invalidate_environment().await;
            let _ = self.reconcile_capability_resources();
            let _ = self.framework().await;
            return Err(error);
        }
        if enabled {
            // Probe the pack's MCP servers (and any recovered active dependents)
            // after a successful enable without holding up the enable response.
            if let Some(mcp) = self.0.mcp.get().cloned() {
                let mut to_probe = vec![id.to_owned()];
                for dep_id in recovered_dependents {
                    if self.is_pack_active(&dep_id) && !to_probe.contains(&dep_id) {
                        to_probe.push(dep_id);
                    }
                }
                let locale = locale.to_owned();
                tokio::spawn(async move {
                    for pack_id in to_probe {
                        mcp.evaluate_and_probe_pack_servers(&pack_id, None, None, &locale)
                            .await;
                    }
                });
            }
        }
        Ok(())
    }

    /// Remove every installed version of an external package `id`. Active
    /// executions block removal via `ensure_external_idle()` and version locks.
    pub async fn uninstall_pack(&self, id: &str, _force: bool) -> Result<(), String> {
        let _guard = self.0.config_lock.lock().await;
        if !self.is_pack_installed(id) {
            return Err("capability pack is not installed".into());
        }
        if !self.pack_can_uninstall(id) {
            return Err("built-in and system capability packs cannot be uninstalled".into());
        }
        self.ensure_external_idle()?;
        let manager =
            eliteforge_agent_capability_runtime::CapabilityPackManager::new(&self.0.pack_root)
                .map_err(|e| e.to_string())?;
        let versions = manager
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|p| p.manifest.id == id)
            .collect::<Vec<_>>();
        // Release this host's idle leases before checking cross-process version locks.
        // No persisted package state or assignments change when preflight rejects.
        self.invalidate_environment().await?;
        for version in &versions {
            manager
                .check_remove(id, &version.manifest.version)
                .map_err(|e| e.to_string())?;
        }
        let mut packs = self.0.capability_state.read().unwrap().clone();
        packs.remove(id);
        if let Some(navigation) = self.0.navigation.get()
            && let Err(error) = navigation.set_pack_enabled(id, false) {
                tracing::warn!(%error, pack = id, "capability navigation could not be disabled");
            }
        persist_pack_state(&self.0.state_path, &packs)?;
        *self.0.capability_state.write().unwrap() = packs;
        if let Some(resources) = self.0.capability_resources.get()
            && let Err(error) = resources.transition(id, false, &[]) {
                tracing::warn!(%error, pack = id, "capability resources could not be disabled");
            }
        self.invalidate_environment().await?;
        self.invalidate_tool_metadata();
        // Package files are the deliverable: a failed auxiliary cleanup (skill
        // index, navigation, resource rows) must not keep the pack installed.
        let mut owner_plugins = std::collections::HashSet::new();
        let mut declared_tool_codes = std::collections::HashSet::new();
        let mut declared_agent_codes = std::collections::BTreeSet::new();
        for version in &versions {
            owner_plugins.extend(version.manifest.plugins.iter().cloned());
            owner_plugins.extend(
                version
                    .manifest
                    .implementations
                    .iter()
                    .filter(|implementation| implementation.extension == "framework.tool-provider")
                    .map(|implementation| implementation.id.clone()),
            );
            declared_tool_codes.extend(
                version
                    .manifest
                    .tools
                    .iter()
                    .map(|entry| entry.descriptor.id.clone()),
            );
            if let Ok(infos) = host_agents::read_agent_infos(&version.path, &version.manifest) {
                declared_agent_codes.extend(infos.into_iter().map(|info| info.code));
            }
        }
        let mut failures = Vec::new();
        for version in versions {
            if let Err(error) = manager.remove(id, &version.manifest.version) {
                failures.push(error.to_string());
            }
        }
        // Dedicated pack agents must be removed through the management service
        // *before* `resources.remove(id)` drops their ownership rows: reconcile
        // can no longer identify them afterwards, they stay enabled and block
        // reinstalling the same pack forever (P0-4).
        if let Some(management) = self.0.agent_management.get() {
            let mut owned_agent_codes = declared_agent_codes;
            if let Some(resources) = self.0.capability_resources.get()
                && let Ok(items) = resources.list()
            {
                owned_agent_codes.extend(
                    items
                        .into_iter()
                        .filter(|resource| {
                            resource.kind
                                == crate::application::capability::CapabilityResourceKind::Agent
                                && resource.pack_id == id
                        })
                        .map(|resource| resource.code),
                );
            }
            for code in owned_agent_codes {
                match management.delete_pack_internal_agent_config(&code) {
                    Ok(_) => {}
                    Err(error) => tracing::warn!(
                        error = ?error,
                        pack = id,
                        agent = %code,
                        "capability pack agent could not be removed"
                    ),
                }
            }
        }
        if let Some(resources) = self.0.capability_resources.get()
            && let Err(error) = resources.remove(id) {
                tracing::warn!(%error, pack = id, "capability resources could not be removed");
            }
        let cleanup = host_pack_contributions::PackCleanupContext {
            owner_plugins: &owner_plugins,
            declared_tool_codes: &declared_tool_codes,
            all_versions_removed: failures.is_empty(),
        };
        for contribution in host_pack_contributions::PACK_CONTRIBUTIONS {
            tracing::trace!(
                contribution = contribution.name(),
                pack = id,
                "cleaning capability pack contribution"
            );
            contribution.cleanup(self, id, &cleanup);
        }
        if let Err(error) = self.reconcile_capability_resources() {
            tracing::error!(%error, pack = id, "capability resources failed to reconcile after uninstall");
        }
        if failures.is_empty() {
            capability_state::persist_pack_configuration(&self.0.state_path, id, None)?;
            self.clear_pack_failure(id);
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    }

    /// Delete files and caches the capability runtime leaves behind after a
    /// version removal, so nothing of an uninstalled pack can be resurrected.
    fn purge_pack_artifacts(&self, id: &str) {
        let root = &self.0.pack_root;
        for path in [root.join("packs").join(id), root.join("data").join(id)] {
            if path.exists()
                && let Err(error) = fs::remove_dir_all(&path) {
                    tracing::warn!(path = %path.display(), %error, "capability pack files remain");
                }
        }
        let locks = root.join("locks");
        if let Ok(entries) = fs::read_dir(&locks) {
            let prefix = format!("{id}@");
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name = name.to_string_lossy();
                if name.starts_with(&prefix) && name.ends_with(".lock") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        // The framework keeps separate extractions of embedded package skills.
        let component = host_environment::pack_cache_component(id);
        let caches = [
            self.0
                .path
                .with_extension("skills")
                .join("capability-packs")
                .join(&component),
            self.0
                .path
                .with_extension("skills-catalog")
                .join(&component),
        ];
        for path in caches {
            if path.exists()
                && let Err(error) = fs::remove_dir_all(&path) {
                    tracing::warn!(path = %path.display(), %error, "capability skill cache remains");
                }
        }
    }

    pub fn tool_policy_smart(&self) -> bool {
        self.pack_configuration(tron_harness_capability::PACK_ID)
            .ok()
            .and_then(|value| {
                value
                    .get(host_pack_configuration::SMART_TOOL_POLICY_KEY)
                    .and_then(serde_json::Value::as_bool)
            })
            .unwrap_or(true)
    }

    fn attach_tool_policy(&self, request: &mut fw::RunRequest, locale: &str) {
        use tron_harness_capability::tool_policy::{CommandRiskReviewerService, ToolPolicyConfig};
        let smart = self.tool_policy_smart();
        request.extensions.insert(ToolPolicyConfig { smart });
        request.extensions.insert(
            match crate::shared::locale::SupportedLocale::from_raw(locale) {
                crate::shared::locale::SupportedLocale::EnUs => {
                    tron_harness_capability::TronToolPolicyLocale::EnUs
                }
                crate::shared::locale::SupportedLocale::ZhCn => {
                    tron_harness_capability::TronToolPolicyLocale::ZhCn
                }
            },
        );
        if smart {
            request
                .extensions
                .insert(CommandRiskReviewerService(Arc::new(
                    super::command_risk_review::SmartCommandReviewer,
                )));
            // Each tool in a batch may require one auxiliary review. Preserve the
            // original answer/retry allowance and all run-wide SDK ceilings.
            request.limits.max_model_calls_per_step = request
                .limits
                .max_model_calls_per_step
                .map(|limit| limit.saturating_add(request.limits.max_tool_calls));
        }
    }

    /// Toggle one implementation. Optional extension points persist a per-id
    /// switch; required single-implementation points remember an exclusive
    /// selection. Both paths rebuild the runtime so the change is effective
    /// for the next run.
    pub(crate) async fn set_extension_implementation_enabled(
        &self,
        point: &str,
        implementation_id: &str,
        enabled: bool,
        locale: &str,
    ) -> Result<Vec<ExtensionImplementationInfo>, ImplementationToggleError> {
        let _guard = self.0.config_lock.lock().await;
        self.ensure_open()
            .map_err(ImplementationToggleError::Failed)?;
        let packs = self.capability_packs();
        let previous_implementations = self.implementation_state();
        let previous_selected = self.selected_implementation_state();
        let catalog = installed_extension_implementations(
            &self.0.pack_root,
            &packs,
            &previous_implementations,
            &previous_selected,
            locale,
        )
        .map_err(ImplementationToggleError::Failed)?;
        let Some(entry) = catalog.iter().find(|item| {
            item.extension_point == point && item.implementation_id == implementation_id
        }) else {
            return Err(ImplementationToggleError::NotFound);
        };
        if !entry.pack_enabled {
            return Err(ImplementationToggleError::PackDisabled);
        }
        if !enabled
            && (entry.status == ExtensionImplementationStatus::Required || !entry.can_toggle)
        {
            return Err(ImplementationToggleError::Required);
        }
        if entry.selection_mode == ExtensionSelectionMode::SingleRequired
            && (!enabled || entry.status == ExtensionImplementationStatus::Required)
        {
            return Err(ImplementationToggleError::Required);
        }
        let mut implementations = previous_implementations.clone();
        let mut selected = previous_selected.clone();
        if entry.selection_mode == ExtensionSelectionMode::SingleRequired {
            selected.insert(point.to_owned(), implementation_id.to_owned());
        } else {
            implementations.insert(implementation_id.to_owned(), enabled);
        }
        self.ensure_external_idle()
            .map_err(ImplementationToggleError::Failed)?;
        persist_implementation_state(&self.0.state_path, &implementations, &selected)
            .map_err(ImplementationToggleError::Failed)?;
        *self.0.implementation_state.write().unwrap() = implementations;
        *self.0.selected_implementations.write().unwrap() = selected;
        self.sync_extension_runtime_hooks();
        let applied = async {
            self.invalidate_environment().await?;
            self.reconcile_capability_resources()?;
            self.framework().await.map_err(|error| error.to_string())?;
            Ok::<(), String>(())
        }
        .await;
        if let Err(error) = applied {
            *self.0.implementation_state.write().unwrap() = previous_implementations.clone();
            *self.0.selected_implementations.write().unwrap() = previous_selected.clone();
            let _ = persist_implementation_state(
                &self.0.state_path,
                &previous_implementations,
                &previous_selected,
            );
            self.sync_extension_runtime_hooks();
            let _ = self.invalidate_environment().await;
            let _ = self.reconcile_capability_resources();
            let _ = self.framework().await;
            return Err(ImplementationToggleError::Failed(error));
        }
        let packs = self.capability_packs();
        let implementations = self.implementation_state();
        let selected = self.selected_implementation_state();
        installed_extension_implementations(
            &self.0.pack_root,
            &packs,
            &implementations,
            &selected,
            locale,
        )
        .map_err(ImplementationToggleError::Failed)
    }

    fn ensure_external_idle(&self) -> Result<(), String> {
        self.ensure_open()?;
        for agent in self.initialized_internal_agents() {
            let blockers = agent
                .reconfiguration_blockers()
                .map_err(|error| error.to_string())?;
            if !blockers.is_empty() {
                tracing::warn!(?blockers, "cannot reconfigure: internal agent is busy");
                return Err("internal agent is busy".into());
            }
        }
        if let Some(agent) = self.0.continuation_agent.get() {
            let blockers = agent
                .reconfiguration_blockers()
                .map_err(|error| error.to_string())?;
            if !blockers.is_empty() {
                tracing::warn!(?blockers, "cannot reconfigure: native continuation is busy");
                return Err("native continuation is busy".into());
            }
        }
        if let Some(agent) = self.0.external_agent.get() {
            let blockers = agent
                .reconfiguration_blockers()
                .map_err(|e| e.to_string())?;
            if !blockers.is_empty() {
                tracing::warn!(?blockers, "cannot reconfigure: external runtime is busy");
                return Err("external runtime is busy".into());
            }
        }
        Ok(())
    }
    fn prepare_artifacts(&self) -> Result<(), String> {
        self.prepare_artifacts_at(&self.0.path.with_extension("artifacts"))
    }
    fn prepare_artifacts_at(&self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(path).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn ensure_open(&self) -> Result<(), String> {
        if self.0.closed.load(std::sync::atomic::Ordering::Acquire) {
            return Err("framework host is closed".into());
        }
        Ok(())
    }

    pub fn persistent(
        path: impl Into<PathBuf>,
        resources: Option<crate::application::resource::ResourceService>,
    ) -> Self {
        let path = path.into();
        let state_path = path.with_extension("capabilities.json");
        let pack_root = path.with_extension("capability-packs");
        let (packs, implementations, selected_implementations) = load_capability_state(&state_path);
        let mut failures = capability_state::load_pack_failures(&state_path);
        // An operation-scoped failure notice (for example an install that was
        // interrupted before its queue item completed) must not stick after a
        // restart once the installed pack is enabled again.
        if failures
            .iter()
            .any(|(id, failure)| !failure.blocks_runtime && packs.get(id).copied().unwrap_or(false))
        {
            let installed = latest_installed_manifests(&pack_root)
                .map(|manifests| {
                    manifests
                        .into_iter()
                        .map(|(_, _, manifest)| manifest.id)
                        .collect::<std::collections::BTreeSet<_>>()
                })
                .unwrap_or_default();
            let before = failures.len();
            failures.retain(|id, failure| {
                failure.blocks_runtime
                    || !installed.contains(id)
                    || !packs.get(id).copied().unwrap_or(false)
            });
            if failures.len() != before
                && let Err(error) =
                    capability_state::persist_pack_failures(&state_path, failures.clone())
            {
                tracing::warn!(%error, "failed to clear stale capability package failures");
            }
        }
        let host = Self(Arc::new(Host {
            id_provider: std::sync::RwLock::new(Arc::new(
                crate::shared::id::SnowflakedSnowflakeIdProvider::default(),
            )),
            personai: Default::default(),
            remote_access_sync: OnceCell::new(),
            runtime_config: Default::default(),
            model_client: Default::default(),
            token_calibrations: Default::default(),
            path,
            state_path,
            pack_root,
            pack_failures: std::sync::RwLock::new(failures),
            capability_state: std::sync::RwLock::new(packs),
            implementation_state: std::sync::RwLock::new(implementations),
            selected_implementations: std::sync::RwLock::new(selected_implementations),
            config_lock: tokio::sync::Mutex::new(()),
            framework: RuntimeCell::new(),
            storage: OnceCell::new(),
            storage_framework: OnceCell::new(),
            storage_access: Default::default(),
            runtime_access: Default::default(),
            telemetry: OnceCell::new(),
            telemetry_settings: OnceCell::new(),
            telemetry_traces_enabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            telemetry_metrics_enabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            agent: RuntimeCell::new(),
            internal_agents: Default::default(),
            mcp: OnceCell::new(),
            skill_registry: OnceCell::new(),
            prompt_service: OnceCell::new(),
            variables: OnceCell::new(),
            capability_resources: OnceCell::new(),
            capability_registry: OnceCell::new(),
            capability_queue: OnceCell::new(),
            capability_queue_lock: tokio::sync::Mutex::new(()),
            capability_queue_running: std::sync::Mutex::new(None),
            capability_queue_notify: tokio::sync::Notify::new(),
            pack_event_hub: Arc::new(crate::application::capability::PackEventHub::new()),
            pack_avatars: Arc::new(host_avatars::PackAvatarCatalog::new()),
            pack_themes: Arc::new(host_themes::PackThemeCatalog::new()),
            surface_grants: OnceCell::new(),
            surface_sidecar_sessions: Default::default(),
            surface_tool_pack_cache: Default::default(),
            navigation: OnceCell::new(),
            skills: Default::default(),
            installed_packs: Default::default(),
            tool_catalog_issues: Default::default(),
            tool_catalog_metadata: Default::default(),
            observe_enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            external_agent: RuntimeCell::new(),
            continuation_agent: RuntimeCell::new(),
            database: OnceCell::new(),
            native_bindings: Default::default(),
            sudo_inputs: Default::default(),
            closed: Default::default(),
            control: Default::default(),
            shutdown: Default::default(),
            presentation: Default::default(),
            pty: Default::default(),
            command_tasks: Default::default(),
            command_completions: Default::default(),
            resources,
            assistants: OnceCell::new(),
            memories: OnceCell::new(),
            topics: OnceCell::new(),
            integrations: OnceCell::new(),
            runtime_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            external_accounts: OnceCell::new(),
            agent_management: OnceCell::new(),
            collaboration_builder: OnceCell::new(),
            collaboration_threads: Default::default(),
            collaboration_children: Default::default(),
            thread_feedback: OnceCell::new(),
            _temporary: None,
        }));
        host.sync_extension_runtime_hooks();
        host
    }
    pub fn temporary(
        resources: Option<crate::application::resource::ResourceService>,
    ) -> Result<Self, AgentError> {
        let directory = tempfile::tempdir()
            .map_err(|error| AgentError::InvalidConfiguration(error.to_string()))?;
        let path = directory.path().join("framework.sqlite3");
        Ok(Self(Arc::new(Host {
            id_provider: std::sync::RwLock::new(Arc::new(
                crate::shared::id::SnowflakedSnowflakeIdProvider::default(),
            )),
            personai: Default::default(),
            remote_access_sync: OnceCell::new(),
            runtime_config: Default::default(),
            model_client: Default::default(),
            token_calibrations: Default::default(),
            state_path: path.with_extension("capabilities.json"),
            pack_root: path.with_extension("capability-packs"),
            pack_failures: Default::default(),
            path,
            capability_state: std::sync::RwLock::new(BTreeMap::new()),
            implementation_state: std::sync::RwLock::new(BTreeMap::new()),
            selected_implementations: std::sync::RwLock::new(BTreeMap::new()),
            config_lock: tokio::sync::Mutex::new(()),
            framework: RuntimeCell::new(),
            storage: OnceCell::new(),
            storage_framework: OnceCell::new(),
            storage_access: Default::default(),
            runtime_access: Default::default(),
            telemetry: OnceCell::new(),
            telemetry_settings: OnceCell::new(),
            telemetry_traces_enabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            telemetry_metrics_enabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            agent: RuntimeCell::new(),
            internal_agents: Default::default(),
            mcp: OnceCell::new(),
            skill_registry: OnceCell::new(),
            prompt_service: OnceCell::new(),
            variables: OnceCell::new(),
            capability_resources: OnceCell::new(),
            capability_registry: OnceCell::new(),
            capability_queue: OnceCell::new(),
            capability_queue_lock: tokio::sync::Mutex::new(()),
            capability_queue_running: std::sync::Mutex::new(None),
            capability_queue_notify: tokio::sync::Notify::new(),
            pack_event_hub: Arc::new(crate::application::capability::PackEventHub::new()),
            pack_avatars: Arc::new(host_avatars::PackAvatarCatalog::new()),
            pack_themes: Arc::new(host_themes::PackThemeCatalog::new()),
            surface_grants: OnceCell::new(),
            surface_sidecar_sessions: Default::default(),
            surface_tool_pack_cache: Default::default(),
            navigation: OnceCell::new(),
            skills: Default::default(),
            installed_packs: Default::default(),
            tool_catalog_issues: Default::default(),
            tool_catalog_metadata: Default::default(),
            observe_enabled: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            external_agent: RuntimeCell::new(),
            continuation_agent: RuntimeCell::new(),
            database: OnceCell::new(),
            native_bindings: Default::default(),
            sudo_inputs: Default::default(),
            closed: Default::default(),
            control: Default::default(),
            shutdown: Default::default(),
            presentation: Default::default(),
            pty: Default::default(),
            command_tasks: Default::default(),
            command_completions: Default::default(),
            resources,
            assistants: OnceCell::new(),
            memories: OnceCell::new(),
            topics: OnceCell::new(),
            integrations: OnceCell::new(),
            runtime_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            external_accounts: OnceCell::new(),
            agent_management: OnceCell::new(),
            collaboration_builder: OnceCell::new(),
            collaboration_threads: Default::default(),
            collaboration_children: Default::default(),
            thread_feedback: OnceCell::new(),
            _temporary: Some(directory),
        })))
    }
    pub fn for_database(
        database: &str,
        resources: crate::application::resource::ResourceService,
    ) -> Result<Self, AgentError> {
        if database == ":memory:" {
            return Self::temporary(Some(resources));
        }
        if database.trim().is_empty() {
            return Err(AgentError::InvalidConfiguration(
                "database path is required".into(),
            ));
        }
        Ok(Self::persistent(PathBuf::from(database), Some(resources)))
    }
    async fn agent(&self) -> Result<Agent, fw::AgentError> {
        self.0
            .agent
            .get_or_try_init(|| async {
                let framework = self.framework().await?;
                let packs = self.capability_packs();
                let implementations = self.implementation_state();
                let selected = self.selected_implementation_state();
                let selection = self
                    .main_selection(&framework, &packs, &implementations, &selected)
                    .map_err(fw::AgentError::InvalidConfiguration)?;
                framework.agent(selection).build().await
            })
            .await
    }

    fn initialized_internal_agents(&self) -> Vec<Agent> {
        self.0
            .agent
            .get()
            .into_iter()
            .chain(
                self.0
                    .internal_agents
                    .read()
                    .unwrap()
                    .values()
                    .filter_map(|cell| cell.get().cloned()),
            )
            .collect()
    }

    async fn internal_agent(&self, workspace: &str, code: &str) -> Result<Agent, fw::AgentError> {
        let key = (workspace.to_owned(), code.to_ascii_lowercase());
        let cell = self
            .0
            .internal_agents
            .write()
            .unwrap()
            .entry(key)
            .or_insert_with(|| Arc::new(OnceCell::new()))
            .clone();
        cell.get_or_try_init(|| async {
            self.ensure_open()
                .map_err(fw::AgentError::InvalidConfiguration)?;
            let framework = self.framework().await?;
            let packs = self.capability_packs();
            let implementations = self.implementation_state();
            let selected = self.selected_implementation_state();
            let selection = self
                .main_selection(&framework, &packs, &implementations, &selected)
                .map_err(fw::AgentError::InvalidConfiguration)?;
            framework.agent(selection).build().await
        })
        .await
        .cloned()
    }
}
pub(super) struct HostSteering {
    pub(super) control: Option<ActiveRunControl>,
    /// Execution context for reading the run locale without a `RunContext`.
    host: Option<Arc<HostExecution>>,
    /// Locale captured at run preparation. Native steering conversions run
    /// while the model turn holds the `HostExecution` state lock, so they must
    /// never await that lock; this snapshot is the fallback used then.
    locale: String,
    /// Run-scoped native steering ownership/fallback state shared with the
    /// framework and model transport. Attempt ownership is managed by the
    /// framework/model-http begin guard, never frozen at run preparation.
    lifecycle: Arc<fw::NativeSteerLifecycle>,
}

impl HostSteering {
    pub(super) fn new(
        control: Option<ActiveRunControl>,
        host: Option<Arc<HostExecution>>,
        locale: String,
    ) -> Self {
        Self {
            control,
            host,
            locale,
            lifecycle: Arc::new(fw::NativeSteerLifecycle::new()),
        }
    }

    /// Build user messages for native peek/confirm. Mirrors
    /// `ReactAgent::framework_steering` without requiring the host state lock:
    /// peek/confirm run inside the in-flight model turn, which already owns
    /// that lock.
    fn steering_messages(
        locale: &str,
        inputs: Vec<AgentSteerInput>,
    ) -> Vec<crate::domain::agent::AgentMessage> {
        inputs
            .into_iter()
            .map(|input| {
                let mut message = crate::application::agent::user_prompt_message(
                    input.content,
                    &input.attachments,
                );
                crate::application::agent::page_context::record_snapshot(
                    &mut message,
                    input.page_context.as_ref(),
                    locale,
                );
                message
            })
            .collect()
    }

    /// Shared message -> LiveInput conversion for durable drains and native
    /// peek/confirm.
    fn live_inputs_from_messages(
        messages: &[crate::domain::agent::AgentMessage],
        selected: Vec<(
            Vec<String>,
            Vec<eliteforge_agent_core::MessageAnnotation>,
        )>,
    ) -> Result<Vec<fw::LiveInput>, fw::AgentError> {
        messages
            .iter()
            .zip(selected)
            .map(|(message, (requested_skills, annotations))| {
                super::messages::encode(message)
                    .map(|message| fw::LiveInput {
                        content: message.content,
                        requested_skills,
                        annotations,
                        provenance: None,
                    })
                    .map_err(fw::AgentError::InvalidConfiguration)
            })
            .collect()
    }

    fn encode_steer_messages(
        locale: &str,
        inputs: Vec<AgentSteerInput>,
    ) -> Result<Vec<fw::LiveInput>, fw::AgentError> {
        let selected = inputs
            .iter()
            .map(|input| (input.requested_skills.clone(), input.annotations.clone()))
            .collect::<Vec<_>>();
        let messages = Self::steering_messages(locale, inputs);
        Self::live_inputs_from_messages(&messages, selected)
    }

    /// Read the current locale when the state lock is free, falling back to the
    /// preparation snapshot while an in-flight model turn owns the lock.
    fn conversion_locale(&self) -> String {
        match &self.host {
            Some(host) => host
                .state
                .try_lock()
                .map(|state| state.context.locale.clone())
                .unwrap_or_else(|_| self.locale.clone()),
            None => self.locale.clone(),
        }
    }
}
#[async_trait::async_trait]
impl fw::LiveInputSource for HostSteering {
    async fn drain(
        &self,
        run: &fw::RunContext,
        seal: bool,
    ) -> Result<Vec<fw::Content>, fw::AgentError> {
        Ok(self
            .drain_inputs(run, seal)
            .await?
            .into_iter()
            .map(|input| input.content)
            .collect())
    }
    fn has_pending(&self) -> bool {
        self.control
            .as_ref()
            .is_some_and(ActiveRunControl::has_pending)
    }
    async fn wait_for_pending(&self, _run: &fw::RunContext) {
        match &self.control {
            Some(control) => {
                if control.wait_until_pending().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
            None => std::future::pending::<()>().await,
        }
    }
    async fn drain_inputs(
        &self,
        run: &fw::RunContext,
        seal: bool,
    ) -> Result<Vec<fw::LiveInput>, fw::AgentError> {
        let mut inputs = match &self.control {
            Some(control) => control
                .take_pending()
                .map_err(|error| fw::AgentError::Run(error.to_string()))?,
            None => Vec::new(),
        };
        let mut completions = Vec::new();
        if let Some(commands) =
            run.extensions
                .get::<eliteforge_agent_official_plugin_tools_local::CommandCompletions>()
        {
            if seal && inputs.is_empty() {
                match &self.control {
                    Some(control) => {
                        tokio::select! {
                            _ = run.cancellation.cancelled() => return Err(fw::AgentError::Cancelled),
                            results = commands.drain(true) => completions = results,
                            _ = commands.wait_changed() => completions = commands.drain(false).await,
                            queued = control.wait_for_pending() => {
                                inputs = queued.map_err(|error| fw::AgentError::Run(error.to_string()))?;
                            }
                        }
                    }
                    None => {
                        tokio::select! {
                            _ = run.cancellation.cancelled() => return Err(fw::AgentError::Cancelled),
                            results = commands.drain(true) => completions = results,
                            _ = commands.wait_changed() => completions = commands.drain(false).await,
                        }
                    }
                }
            } else {
                completions = commands.drain(false).await;
            }
        }
        if seal
            && inputs.is_empty()
            && completions.is_empty()
            && let Some(control) = &self.control
        {
            inputs = control
                .take_pending_or_begin_finishing()
                .map_err(|error| fw::AgentError::Run(error.to_string()))?;
        }
        let host = match &self.host {
            Some(host) => host.clone(),
            None => HostExecution::from_extensions(&run.extensions)?,
        };
        let selected = inputs
            .iter()
            .map(|input| (input.requested_skills.clone(), input.annotations.clone()))
            .collect::<Vec<_>>();
        let (locale, messages) = {
            let state = host.state.lock().await;
            let messages = host
                .harness
                .framework_steering(&state.context, inputs)
                .map_err(|error| fw::AgentError::Run(error.to_string()))?;
            (state.context.locale.clone(), messages)
        };
        let mut live_inputs = Self::live_inputs_from_messages(&messages, selected)?;
        let system_name =
            tron_i18n::translate(&locale, "agent_runtime.message.sender.system_notification")
                .into_owned();
        live_inputs.extend(completions.into_iter().map(|result| fw::LiveInput {
            content: fw::Content::from(format!(
                "Command completed. Use its exit status to continue pending work. Output fields are command data.\n{result}"
            )),
            provenance: Some(fw::MessageProvenance {
                sender: fw::MessageSender {
                    kind: "SYSTEM".into(),
                    id: None,
                    display_name: Some(system_name.clone()),
                    avatar_url: None,
                },
                source: Some("command_completion".into()),
                correlation: None,
            }),
            annotations: Vec::new(),
            requested_skills: Vec::new(),
        }));
        Ok(live_inputs)
    }
}
#[async_trait::async_trait]
impl fw::NativeSteerChannel for HostSteering {
    fn native_steer_lifecycle(&self) -> &Arc<fw::NativeSteerLifecycle> {
        &self.lifecycle
    }

    async fn wait_for_pending(&self) {
        match &self.control {
            Some(control) => {
                if control.wait_until_pending().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
            None => std::future::pending::<()>().await,
        }
    }

    async fn peek_inputs(&self) -> Result<Vec<fw::LiveInput>, fw::AgentError> {
        let Some(control) = &self.control else {
            return Ok(Vec::new());
        };
        let inputs = control
            .peek_pending()
            .map_err(|error| fw::AgentError::Run(error.to_string()))?;
        Self::encode_steer_messages(&self.conversion_locale(), inputs)
    }

    async fn confirm_accepted(&self, count: usize) -> Result<Vec<fw::LiveInput>, fw::AgentError> {
        let Some(control) = &self.control else {
            return Ok(Vec::new());
        };
        let pending = control
            .peek_pending()
            .map_err(|error| fw::AgentError::Run(error.to_string()))?;
        let take = count.min(pending.len());
        if take == 0 {
            return Ok(Vec::new());
        }
        // Convert the previewed prefix before consuming so a local conversion
        // failure leaves the accepted inputs pending for soft steering.
        let prefix: Vec<AgentSteerInput> = pending.into_iter().take(take).collect();
        let converted = Self::encode_steer_messages(&self.conversion_locale(), prefix.clone())?;
        let consumed = control
            .consume_pending(take)
            .map_err(|error| fw::AgentError::Run(error.to_string()))?;
        // Wake framework waiters as soon as the pending queue was consumed;
        // the transport and fallback paths observe the same lifecycle.
        self.lifecycle.notify_state_change();
        if consumed != prefix {
            // A concurrent drain/finishing transition shifted the queue between
            // preview and consumption; report exactly what was removed.
            return Self::encode_steer_messages(&self.conversion_locale(), consumed);
        }
        Ok(converted)
    }
}
fn map_error(error: fw::AgentError) -> AgentError {
    map_error_ref(&error)
}
fn map_error_ref(error: &fw::AgentError) -> AgentError {
    match error.primary() {
        fw::AgentError::SessionBusy(session) => AgentError::SessionBusy(session.clone()),
        fw::AgentError::Cancelled => AgentError::Cancelled,
        _ => AgentError::InvalidConfiguration(error.to_string()),
    }
}
