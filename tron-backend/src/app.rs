use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

mod assistant_heartbeat_check;
pub(crate) mod assistant_runner;
mod assistant_session_recovery;
mod automation_runner;
mod capability_queue_runner;
mod mcp_health_runner;
mod routing;
mod startup;
mod state_extractors;
mod workspace_task_ops;

use axum::{Router, routing::get};
use socketioxide::SocketIo;

use crate::{
    adapters::{
        inbound::http::{
            auth::require_profile, frontend::routes as frontend_routes,
            mcp::routes::transport_routes as mcp_transport_routes,
        },
        inbound::socket::terminal as terminal_socket,
        outbound::{
            config::YamlSystemConfigStore,
            crypto::VariableCipherProvider,
            model::{
                HttpLlmRuntimeClient, HttpModelClient, HttpModelProviderClient,
                PersonAiModelProviderClient,
            },
            persistence::{
                InMemoryAgentEventReplayStore, SqliteAgentManagementRepository,
                SqliteAgentRunRepository, SqliteAutomationRepository,
                SqliteChatRepository, SqliteConnectionRepository, SqliteDirectoryRepository,
                SqliteMcpRepository,
                SqliteNavigationRepository, SqliteProjectRepository, SqlitePromptRepository,
                SqliteResourceRepository, SqliteSkillRegistryRepository,
                SqliteTaskRepository, SqliteTopicRepository, SqliteVariableRepository,
                SqliteWorkspaceRepository,
            },
            resource_storage::LocalObjectStorage,
            s3_storage::S3ObjectStorage,
        },
    },
    application::agent::{
        ActiveRunRegistry, AgentAguiReplayStore, AgentAguiStreamService, AgentInvocationService,
        AgentManagementService, AgentRunHistoryService, ModelClient, register_default_agent_tools,
    },
    application::automation::AutomationService,
    application::chat::ChatService,
    application::connector::IntegrationService,
    application::directory::DirectoryService,
    application::external_account::{ExternalAccountRedirectConfig, ExternalAccountService},
    application::llm::LlmRuntimeService,
    application::mcp::McpService,
    application::model::ModelService,
    application::model_provider::ModelProviderService,
    application::model_router::LlmModelRouter,
    application::navigation::NavigationService,
    application::profile::ProfileRegistryService,
    application::project::ProjectService,
    application::prompt::PromptService,
    application::resource::{ObjectStorage, ResourceService},
    application::short_term_memory::ShortTermMemoryService,
    application::skill::SkillRegistryService,
    application::system_config::SystemConfigService,
    application::task::TaskService,
    application::terminal::TerminalService,
    application::topic::TopicService,
    application::variable::VariableService,
    application::workspace::WorkspaceService,
    config::{AppConfig, ResourceStorageProfile},
    domain::agent::ToolRegistry,
    health::{health, readiness},
    openapi::routes as openapi_routes,
    shared::{
        event_bus::{AguiEventSink, EventBusHandle, EventBusRuntimeBuilder},
        http_client::HttpClientPool,
        id::{IdGenerator, SnowflakeIdProvider, SnowflakedSnowflakeIdProvider},
    },
};

pub use self::startup::{AppBootstrapError, AppReadiness, AppReadinessStatus};
use self::{
    automation_runner::MainAgentAutomationRunner,
    routing::{build_profile_routes, build_protected_routes},
    startup::cleanup_legacy_graph_storage,
};

static GLOBAL_APP_STATE: OnceLock<AppState> = OnceLock::new();

#[derive(Clone)]
pub struct AppState(Arc<AppStateInner>);

/// Services shared by routes, middleware and background workers. Cloning the
/// HTTP state must not clone every service's configuration and lookup tables.
#[derive(Clone)]
pub struct AppStateInner {
    pub assistant_memory: crate::application::assistant_memory::AssistantMemoryService,
    pub assistants: crate::application::assistant::AssistantService,
    pub config: AppConfig,
    #[doc(hidden)]
    pub remote_access: Arc<std::sync::RwLock<crate::config::RemoteAccessConfig>>,
    pub remote_listener_active: Arc<std::sync::atomic::AtomicBool>,
    /// Port the dedicated remote listener bound; `0` while it is not running.
    pub remote_listener_port: Arc<std::sync::atomic::AtomicU16>,
    pub disk_usage: crate::adapters::outbound::observability::disk_usage::LocalDiskUsage,
    _temporary_database: Option<Arc<tempfile::TempDir>>,
    _agent_collaboration_builder: Arc<crate::application::agent::AgentRunContextBuilder>,
    pub readiness: AppReadiness,
    pub agui_events: Arc<AguiEventSink>,
    pub agui_replay_store: Arc<dyn AgentAguiReplayStore>,
    pub agent_presentation: AgentAguiStreamService,
    #[doc(hidden)]
    pub remote_service:
        std::sync::OnceLock<Arc<eliteforge_agent_remote_server::RemoteAccessService>>,
    pub agent_model_client: Arc<dyn ModelClient>,
    pub runtime_http_client: reqwest::Client,
    pub agent_management: AgentManagementService,
    pub agent_runs: AgentRunHistoryService,
    pub agent_tool_registry: Arc<ToolRegistry>,
    pub agent_framework: crate::application::agent::FrameworkHost,
    pub agent_terminal: Arc<dyn crate::application::agent::AgentTerminal>,
    pub active_runs: ActiveRunRegistry,
    pub projects: ProjectService,
    pub directories: DirectoryService,
    pub integrations: IntegrationService,
    pub topics: TopicService,
    pub automations: AutomationService,
    pub chats: ChatService,
    pub session_imports: crate::application::session_import::SessionImportService,
    pub short_term_memory: ShortTermMemoryService,
    pub event_bus: EventBusHandle,
    pub tasks: TaskService,
    pub terminal: TerminalService,
    pub variables: VariableService,
    pub resources: ResourceService,
    pub workspaces: WorkspaceService,
    pub skills: SkillRegistryService,
    pub capability_registry: crate::application::capability::GitHubCapabilityRegistry,
    pub surface_grants: crate::application::capability::CapabilitySurfaceGrantService,
    pub system_config: SystemConfigService,
    pub skins: crate::application::skin::SkinService,
    pub models: ModelService,
    pub model_providers: ModelProviderService,
    pub prompts: PromptService,
    pub profiles: ProfileRegistryService,
    pub llm_runtime: LlmRuntimeService,
    pub llm_router: LlmModelRouter,
    pub mcp: McpService,
    pub navigation: NavigationService,
    pub external_accounts: Arc<ExternalAccountService>,
}

impl std::ops::Deref for AppState {
    type Target = AppStateInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for AppState {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // Host setup may replace a service before building its router. Preserve
        // value isolation for that explicit mutation; requests only share reads.
        Arc::make_mut(&mut self.0)
    }
}

impl AppState {
    /// Late-bound handle used by the remote-access capability pack. The pack is
    /// built while the framework host is assembled, before `AppState` exists, so
    /// its host adapter resolves the running state lazily.
    pub(crate) fn install_global(state: &AppState) {
        let _ = GLOBAL_APP_STATE.set(state.clone());
    }

    pub(crate) fn global() -> Option<&'static AppState> {
        GLOBAL_APP_STATE.get()
    }

    pub(super) fn downgrade(&self) -> std::sync::Weak<AppStateInner> {
        Arc::downgrade(&self.0)
    }

    pub(super) fn upgrade(weak: &std::sync::Weak<AppStateInner>) -> Option<Self> {
        weak.upgrade().map(Self)
    }

    /// Whether the dedicated remote listener finished binding at startup.
    pub fn remote_access_active(&self) -> bool {
        self.0
            .remote_listener_active
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn set_remote_access_active(&self, active: bool) {
        self.0
            .remote_listener_active
            .store(active, std::sync::atomic::Ordering::Relaxed);
    }

    /// Port the dedicated remote listener is serving on, when it is running.
    pub fn remote_listen_port(&self) -> Option<u16> {
        match self
            .0
            .remote_listener_port
            .load(std::sync::atomic::Ordering::Relaxed)
        {
            0 => None,
            port => Some(port),
        }
    }

    pub fn set_remote_listen_port(&self, port: Option<u16>) {
        self.0
            .remote_listener_port
            .store(port.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
    }

    pub(crate) fn assistant_invocation_service(&self) -> AgentInvocationService {
        AgentInvocationService::new(
            self.workspaces.clone(),
            self.variables.clone(),
            self.skills.clone(),
            self.agent_management.clone(),
            self.agent_runs.clone(),
            self.mcp.clone(),
            self.event_bus.clone(),
            self.agent_model_client.clone(),
            self.agent_tool_registry.clone(),
            self.runtime_http_client.clone(),
        )
        .with_framework_host(self.agent_framework.clone())
        .with_active_runs(self.active_runs.clone())
        .with_short_term_memory(self.short_term_memory.clone())
        .with_prompt_service(self.prompts.clone())
        .with_profiles(self.profiles.clone())
        .with_platform_scope()
        .with_assistant_work_context(self.assistants.clone())
    }

    /// Resolve the explicit entity time zone bound to a chat session (task first,
    /// then automation); returns `None` to fall back to the active profile time zone.
    pub(crate) fn session_time_zone(
        &self,
        session: &crate::domain::chat::ChatSession,
    ) -> Option<String> {
        if let Some(task_code) = session
            .task_code
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
            && let Ok(task) = self.tasks.get_task(task_code)
        {
            return Some(task.timezone);
        }
        if session.source_type == crate::domain::chat::ChatSessionSourceType::Automation
            && let Some(automation_code) = session
                .source_code
                .as_deref()
                .map(str::trim)
                .filter(|code| !code.is_empty())
            && let Ok(automation) = self.automations.get_automation(automation_code)
        {
            return Some(automation.timezone);
        }
        None
    }
    pub fn new(config: AppConfig) -> Result<Self, AppBootstrapError> {
        Self::new_with_id_provider(config, Arc::new(SnowflakedSnowflakeIdProvider::default()))
    }

    pub fn new_with_id_provider<I>(
        config: AppConfig,
        id_provider: Arc<I>,
    ) -> Result<Self, AppBootstrapError>
    where
        I: SnowflakeIdProvider + IdGenerator + 'static,
    {
        let profiles = if config.database_url == ":memory:" {
            ProfileRegistryService::new(":memory:")
        } else {
            ProfileRegistryService::from_environment()
        }
        .map_err(|source| AppBootstrapError::ProfileRegistryInitFailed { source })?;
        Self::new_with_profiles(config, id_provider, profiles)
    }

    /// Explicit identity registry for embedded hosts and isolated integration tests.
    pub fn new_with_profiles<I>(
        mut config: AppConfig,
        id_provider: Arc<I>,
        profiles: ProfileRegistryService,
    ) -> Result<Self, AppBootstrapError>
    where
        I: SnowflakeIdProvider + IdGenerator + 'static,
    {
        let temporary_database = if config.database_url == ":memory:" {
            let directory = Arc::new(
                tempfile::tempdir()
                    .map_err(|source| AppBootstrapError::DatabaseInitFailed { source })?,
            );
            config.database_url = directory
                .path()
                .join("tron.sqlite3")
                .to_string_lossy()
                .into_owned();
            Some(directory)
        } else {
            None
        };
        let profile = profiles.current_context()
            .map_err(|source| AppBootstrapError::ProfileRegistryInitFailed { source })?;
        if temporary_database.is_none() {
            config.scope_to_profile(&profile.profile_id)
                .map_err(|source| AppBootstrapError::DatabaseInitFailed { source })?;
        }
        let runtime_config =
            crate::application::system_config::BackendRuntimeConfig::new(config.clone());
        let agui_events = Arc::new(AguiEventSink::new(&config.event_bus));
        let agui_replay_store = Arc::new(InMemoryAgentEventReplayStore::new());
        let agent_presentation = AgentAguiStreamService::with_replay_store(
            agui_events.clone(),
            agui_replay_store.clone(),
        )
        .with_transient_protocol();
        let event_bus = EventBusRuntimeBuilder::new(config.event_bus.clone(), id_provider.clone())
            .register_sink(agui_events.clone())
            .register_sink(agui_replay_store.clone())
            .build();
        let http_client_pool = HttpClientPool::from_profiles(&config.http_clients)
            .expect("http client pool should initialize");
        let model_inference_client = http_client_pool.model_inference_client();
        let runtime_http_client = http_client_pool.runtime_control_client();
        let workspaces = build_workspace_service(&config.database_url, event_bus.clone());
        let navigation =
            build_navigation_service(&config.database_url, config.navigation.max_depth)
                .with_runtime_config(runtime_config.clone());
        workspaces
            .ensure_default_workspace(&profile.profile_id, &profile.display_name)
            .map_err(|err| AppBootstrapError::DatabaseInitFailed {
                source: std::io::Error::other(err.to_string()),
            })?;
        let projects = build_project_service(&config.database_url, workspaces.clone());
        let directories = DirectoryService::new(
            SqliteDirectoryRepository::connect(&config.database_url)
                .expect("directory SQLite repository should initialize"),
            workspaces.clone(),
            crate::adapters::outbound::native_directory_picker::NativeDirectoryPicker::default(),
        );
        let tasks = build_task_service(
            &config.database_url,
            workspaces.clone(),
            profiles.clone(),
            event_bus.clone(),
        );
        let terminal = TerminalService::new(
            workspaces.clone(),
            config.terminal_working_directory.clone(),
        )
        .with_runtime_config(runtime_config.clone());
        let variables = build_variable_service(&config.database_url, workspaces.clone());
        let integrations = IntegrationService::new(
            SqliteConnectionRepository::connect(&config.database_url)
                .expect("connector SQLite repository should initialize"),
            variables.cipher(),
            workspaces.clone(),
            vec![
                Arc::new(eliteforge_agent_official_plugin_connector_github::GitHubProvider),
                Arc::new(eliteforge_agent_official_plugin_connector_gitlab::GitLabProvider),
                Arc::new(eliteforge_agent_official_plugin_connector_gitee::GiteeProvider),
            ],
        )
        .expect("connector providers should initialize");
        let resources = build_resource_service(
            &config.database_url,
            workspaces.clone(),
            &config,
            event_bus.clone(),
        );
        let resources = resources.with_runtime_config(runtime_config.clone());
        let topics = TopicService::new(
            SqliteTopicRepository::connect(&config.database_url)
                .expect("topic SQLite repository should initialize"),
            projects.clone(),
            directories.clone(),
            integrations.clone(),
            resources.clone(),
            tasks.clone(),
        );
        let mcp = build_mcp_service(
            &config.database_url,
            workspaces.clone(),
            variables.clone(),
            runtime_http_client.clone(),
        );
        // Background MCP flows (OAuth callback, pack enable) have no request
        // user context; default to the active profile owner.
        mcp.bind_default_user_code(profile.profile_id.clone());
        let skills =
            build_skill_registry_service(&config.database_url, &config.skills_registry_root);
        let agent_management = build_agent_management_service(
            &config.database_url,
            workspaces.clone(),
            &crate::config::SystemAgentConfig::default(),
        );
        agent_management
            .initialize_default_main_agent()
            .expect("default main Agent");
        if let Err(error) = agent_management.refresh_builtin_agent_defaults() {
            tracing::error!("built-in agent default refresh failed: {error:?}");
        }
        let automations = build_automation_service(
            &config.database_url,
            workspaces.clone(),
            profiles.clone(),
            event_bus.clone(),
        );
        let model_providers = build_model_provider_service(
            &config.database_url, variables.clone(), &profile.profile_id,
        );
        let models = build_model_service(model_providers.clone());
        let agent_model_client = Arc::new(
            HttpModelClient::new(Arc::new(PersonAiModelProviderClient::new(
                HttpModelProviderClient::new(model_inference_client.clone()),
                model_providers.clone(),
            )))
            .with_model_executor(model_providers.model_executor())
            .with_runtime_config(runtime_config.clone()),
        );
        let prompts =
            build_prompt_service(&config.database_url, variables.clone(), id_provider.clone());
        let llm_runtime = LlmRuntimeService::new(
            Arc::new(models.clone()),
            Arc::new(
                HttpLlmRuntimeClient::with_model_client(agent_model_client.clone())
                    .with_prompt_service(prompts.clone()),
            ),
        );
        let llm_router = LlmModelRouter::new(models.clone());
        cleanup_legacy_graph_storage(&config.graph_storage_path);
        let agent_framework = crate::application::agent::FrameworkHost::for_database(
            &config.database_url,
            resources.clone(),
        )
        .expect("initialize Framework storage configuration");
        agent_framework.bind_runtime_config(runtime_config.clone());
        agent_framework.bind_id_provider(id_provider.clone());
        agent_framework.migrate_legacy_system_agents_config(std::path::Path::new(
            &config.application_config_path,
        ));
        agent_management.update_system_agents(&agent_framework.external_agent_commands());
        if let Err(error) = agent_management.bootstrap_registry() {
            tracing::error!("agent management bootstrap scan failed: {error:?}");
        }
        let remote_access = Arc::new(std::sync::RwLock::new(config.remote_access.clone()));
        let external_accounts = Arc::new(
            ExternalAccountService::connect(
                &config.database_url,
                variables.cipher(),
                id_provider.clone(),
                ExternalAccountRedirectConfig {
                    http_port: config.port,
                    remote_access: remote_access.clone(),
                },
                agent_framework.external_account_runtime(),
            )
            .expect("external account storage should initialize"),
        );
        agent_framework
            .bind_external_accounts(external_accounts.clone())
            .expect("external account service binding");
        mcp.bind_external_accounts(external_accounts.clone());
        // Real wiring for the OAuth-callback hook: after an account is saved,
        // re-check the enabled MCP servers bound to it off the callback path.
        {
            let mcp = mcp.clone();
            external_accounts.on_account_authorized(Arc::new(move |event| {
                let mcp = mcp.clone();
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    handle.spawn(async move {
                        mcp.auto_verify_ready_servers_for_account_kind(
                            &event.account_kind,
                            Some(&event.provider_id),
                            Some(&event.owner_user_code),
                            Some(&event.workspace_code),
                            &event.locale,
                        )
                        .await;
                    });
                } else {
                    tracing::warn!(
                        account_kind = %event.account_kind,
                        "MCP auto verify skipped: no async runtime for the OAuth callback"
                    );
                }
            }));
        }
        agent_framework
            .bind_navigation(navigation.clone())
            .expect("capability navigation catalog");
        agent_framework.bind_prompt_service(prompts.clone());
        agent_framework.bind_variables(variables.clone());
        agent_framework
            .bind_personai(model_providers.clone())
            .expect("initial PersonAI tool credentials");
        models.bind_framework_host(agent_framework.clone());
        skills.bind_agents(agent_management.clone());
        agent_framework.bind_agent_management(agent_management.clone());
        let capability_resources=crate::application::capability::CapabilityResources::new(crate::adapters::outbound::persistence::sqlite::capability_repository::SqliteCapabilityRepository::connect(&config.database_url).expect("capability resource storage"));
        let capability_registry = crate::application::capability::GitHubCapabilityRegistry::new(
            runtime_config.clone(),
            agent_framework.pack_root().join(".registry-cache"),
        );
        agent_framework
            .bind_capability_registry(capability_registry.clone())
            .expect("capability registry binding");
        let capability_queue=crate::application::capability::CapabilityQueueService::new(crate::adapters::outbound::persistence::sqlite::capability_queue_repository::SqliteCapabilityQueueRepository::connect(&config.database_url).expect("capability queue storage"));
        agent_management.bind_capabilities(capability_resources.clone());
        agent_management.register_avatar_provider(agent_framework.pack_avatar_provider());
        mcp.bind_capabilities(capability_resources.clone());
        agent_management.bind_mcp(mcp.clone());
        skills.bind_capabilities(capability_resources.clone());
        if let Err(error) = agent_framework.bind_skills(
            skills.clone(),
            capability_resources,
            mcp.clone(),
        ) {
            // A capability cache failure must not prevent the profile from
            // opening; the next startup or pack change retries reconciliation.
            tracing::error!(%error, "capability resource reconciliation failed");
        }
        agent_framework
            .bind_capability_queue(capability_queue)
            .expect("capability queue binding");
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            // Warm the capability registry index in the background so the first
            // open of the capability center does not wait on the network.
            let warmed_registry = capability_registry.clone();
            runtime.spawn(async move {
                if let Err(error) = warmed_registry.get_index(false).await {
                    tracing::warn!(%error, "capability registry index warmup failed");
                }
            });
        }
        agui_replay_store
            .bind_framework(&agent_framework)
            .expect("Framework replay storage");
        agent_framework
            .bind_topics(topics.clone())
            .expect("initial topic binding");
        agent_framework
            .bind_integrations(integrations.clone())
            .expect("initial connector binding");
        agent_framework
            .bind_presentation(agent_presentation.clone())
            .expect("initial presentation binding");
        agent_framework
            .bind_model_client(agent_model_client.clone())
            .expect("initial model client binding");
        let short_term_memory = ShortTermMemoryService::with_host(
            agent_framework.clone(),
            config.short_term_memory.clone(),
        )
        .with_runtime_config(runtime_config.clone());
        let agent_tool_registry = Arc::new(ToolRegistry::default());
        // The application owns this bridge. The host keeps a weak reference because
        // registered product tools may themselves hold the same FrameworkHost.
        let agent_collaboration_builder = Arc::new(
            crate::application::agent::AgentRunContextBuilder::new(
                workspaces.clone(),
                variables.clone(),
                skills.clone(),
                agent_management.clone(),
                mcp.clone(),
                event_bus.clone(),
                agent_tool_registry.clone(),
                Some(short_term_memory.clone()),
                Some(prompts.clone()),
                None,
                Some(Arc::new(
                    crate::adapters::outbound::application_directory::GitApplicationDirectoryInspector,
                )),
            )
            .with_framework_host(Some(agent_framework.clone()))
            .with_profiles(Some(profiles.clone()))
            .with_navigation(Some(navigation.clone()))
            .with_model_router(
                crate::application::model_router::AgentModelRouter::new(
                    models.clone(),
                    model_providers.clone(),
                )
                .with_agent_management(agent_management.clone())
                .with_framework_host(agent_framework.clone()),
            ),
        );
        agent_framework
            .bind_collaboration(&agent_collaboration_builder)
            .expect("initial Agent collaboration binding");
        let agent_terminal: Arc<dyn crate::application::agent::AgentTerminal> = Arc::new(
            crate::adapters::outbound::agent_terminal::LocalAgentTerminal::new(
                agent_framework.pty(),
            ),
        );
        let terminal = terminal.with_framework_host(agent_framework.clone());

        let agent_runs = AgentRunHistoryService::new(
            SqliteAgentRunRepository::with_host(agent_framework.clone())
                .expect("Framework run history"),
        );
        let active_runs = ActiveRunRegistry::new();
        let chats = ChatService::with_id_provider(
            SqliteChatRepository::with_host(agent_framework.clone())
                .expect("Framework chat storage"),
            id_provider.clone(),
        )
        .with_active_runs(active_runs.clone())
        .with_framework_host(agent_framework.clone())
        .with_projects(projects.clone())
        .with_directories(directories.clone())
        .with_topics(topics.clone())
        .with_execution_memory(short_term_memory.clone())
        .with_skill_registry(skills.clone())
        .with_resources(resources.clone())
        .with_prompt_service(prompts.clone())
        .with_llm_router(llm_router.clone())
        .with_event_bus(event_bus.clone());
        register_default_agent_tools(
            agent_tool_registry.as_ref(),
            workspaces.clone(),
            automations.clone(),
            tasks.clone(),
            skills.clone(),
            variables.clone(),
            resources.clone(),
            prompts.clone(),
            mcp.clone(),
            short_term_memory.clone(),
            chats.clone(),
            projects.clone(),
            topics.clone(),
        )
        .expect("default agent tools should register");
        workspaces.bind_session_purger(Arc::new(chats.clone()));
        workspaces.bind_resource_purger(Arc::new(resources.clone()));
        automations.set_execution_runner(Arc::new(MainAgentAutomationRunner::new(
            agent_framework.clone(),
            automations.clone(),
            chats.clone(),
            agent_presentation.clone(),
            agent_management.clone(),
            models.clone(),
            model_providers.clone(),
            AgentInvocationService::new(
                workspaces.clone(),
                variables.clone(),
                skills.clone(),
                agent_management.clone(),
                agent_runs.clone(),
                mcp.clone(),
                event_bus.clone(),
                agent_model_client.clone(),
                agent_tool_registry.clone(),
                runtime_http_client.clone(),
            )
            .with_framework_host(agent_framework.clone())
            .with_directory_inspector(Some(std::sync::Arc::new(
                crate::adapters::outbound::application_directory::GitApplicationDirectoryInspector,
            )))
            .with_short_term_memory(short_term_memory.clone())
            .with_active_runs(active_runs.clone())
            .with_prompt_service(prompts.clone())
            .with_profiles(profiles.clone()),
        )));
        automations
            .bootstrap_scheduler()
            .expect("automation scheduler should initialize");
        let assistants = crate::application::assistant::AssistantService::new(
            crate::adapters::outbound::persistence::sqlite::SqliteAssistantRepository::connect(
                &config.database_url,
            )
            .and_then(|repository| repository.with_framework_host(&agent_framework))
            .expect("PersonAI storage"),
            agent_management.clone(),
        );
        assistants.bootstrap().expect("PersonAI defaults");
        agent_framework.bind_assistants(assistants.clone());
        chats.bind_assistants(assistants.clone());
        // Real wiring for MCP background notices: the MCP service has no
        // AssistantService; the application shell binds a notice sink here.
        mcp.bind_notifications(Arc::new(AssistantMcpNotificationSink {
            assistants: assistants.clone(),
        }));
        crate::application::agent::register_platform_notification_tools(
            agent_tool_registry.as_ref(),
            assistants.clone(),
        )
        .expect("platform notification tools should register");
        crate::application::assistant::register_assistant_tools(
            agent_tool_registry.as_ref(),
            assistants.clone(),
            tasks.clone(),
            agent_framework.clone(),
        )
        .expect("PersonAI tools should register");
        let assistant_memory = crate::application::assistant_memory::AssistantMemoryService::new(
            crate::adapters::outbound::persistence::sqlite::SqliteAssistantMemoryRepository::connect(
                &config.database_url,
            )
            .expect("PersonAI memory storage"),
            skills.clone(),
            std::path::Path::new(&config.skills_registry_root).join(".assistant-candidates"),
        );
        assistant_memory.set_notifications(Arc::new(assistant_runner::MemoryNotifications(
            assistants.clone(),
        )));

        let readiness = AppReadiness::validated_ready();
        let system_config = SystemConfigService::new(Arc::new(YamlSystemConfigStore::new(
            config.application_config_path.clone(),
        )))
        .with_runtime_config(runtime_config)
        .with_shortcut_defaults(Arc::new(
            crate::adapters::outbound::persistence::sqlite::SqliteShortcutDefaults::connect(
                &config.database_url,
            )
            .expect("shortcut defaults storage"),
        ));
        let skin_root = std::path::Path::new(&config.application_config_path)
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("skins");
        let skins = crate::application::skin::SkinService::new(Arc::new(
            crate::adapters::outbound::skin::FileSkinStore::new(skin_root),
        ));
        skins.bind_pack_provider(agent_framework.pack_theme_provider());
        let disk_usage =
            crate::adapters::outbound::observability::disk_usage::LocalDiskUsage::new(&config);
        let session_imports = crate::application::session_import::SessionImportService::new(
            agent_framework.clone(),
            workspaces.clone(),
            directories.clone(),
            agent_management.clone(),
            id_provider,
        );
        let surface_grants = crate::application::capability::CapabilitySurfaceGrantService::new(
            crate::adapters::outbound::persistence::sqlite::capability_surface_grant_repository::SqliteCapabilitySurfaceGrantRepository::connect(&config.database_url)
                .expect("capability surface grant storage should initialize"),
        );
        agent_framework
            .bind_surface_grants(surface_grants.clone())
            .expect("capability surface grants binding");
        let state = Self(Arc::new(AppStateInner {
            assistant_memory,
            assistants,
            config,
            remote_access,
            remote_listener_active: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            remote_listener_port: Arc::new(std::sync::atomic::AtomicU16::new(0)),
            disk_usage,
            _temporary_database: temporary_database,
            _agent_collaboration_builder: agent_collaboration_builder,
            readiness,
            agui_events,
            agui_replay_store,
            agent_presentation,
            remote_service: std::sync::OnceLock::new(),
            agent_model_client,
            runtime_http_client,
            agent_management,
            agent_runs,
            agent_tool_registry,
            agent_framework,
            agent_terminal,
            active_runs,
            projects,
            directories,
            integrations,
            topics,
            automations,
            chats,
            session_imports,
            short_term_memory,
            event_bus,
            models,
            model_providers,
            prompts,
            profiles,
            llm_runtime,
            llm_router,
            mcp,
            navigation,
            external_accounts,
            skills,
            capability_registry,
            surface_grants,
            system_config,
            skins,
            tasks,
            terminal,
            variables,
            resources,
            workspaces,
        }));
        crate::application::assistant::register_workspace_task_tools(
            state.agent_tool_registry.as_ref(),
            Arc::new(workspace_task_ops::PlatformWorkspaceTaskOps::new(&state)),
        )
        .expect("PersonAI workspace task tools should register");
        let sync_state = state.clone();
        state
            .agent_framework
            .bind_remote_access_sync(Arc::new(move || {
                let target = sync_state.clone();
                if let Ok(handle) = tokio::runtime::Handle::try_current() {
                    handle.spawn(async move {
                        crate::application::remote_service::ensure_remote_listener(target).await;
                    });
                }
            }));
        Self::install_global(&state);
        Ok(state)
    }
}

pub fn build_router(config: AppConfig) -> Result<Router, AppBootstrapError> {
    build_router_with_id_provider(config, Arc::new(SnowflakedSnowflakeIdProvider::default()))
}

pub fn build_router_with_id_provider<I>(
    config: AppConfig,
    id_provider: Arc<I>,
) -> Result<Router, AppBootstrapError>
where
    I: SnowflakeIdProvider + IdGenerator + 'static,
{
    let state = AppState::new_with_id_provider(config, id_provider)?;
    build_router_with_state(state)
}

/// Assemble routes from the same state owned by the host lifecycle.
pub fn build_router_with_state(state: AppState) -> Result<Router, AppBootstrapError> {
    start_background_services(&state);
    build_router_inner(state, false)
}

/// Router for the dedicated remote listener. It exposes the mobile-facing API
/// only and requires the pairing token for every request, including requests
/// that reach it from localhost through an FRP tunnel.
pub fn build_remote_router_with_state(state: AppState) -> Result<Router, AppBootstrapError> {
    build_router_inner(state, true)
}

fn start_background_services(state: &AppState) {
    assistant_runner::start(state.clone());
    capability_queue_runner::start(state.clone());
    mcp_health_runner::start(state.clone());
    state.model_providers.start_background_sync();
    state.model_providers.start_person_ai_heartbeat();
}

pub async fn maintain_sqlite_databases() {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(600)).await;
        if let Err(error) = tokio::task::spawn_blocking(|| {
            crate::adapters::outbound::persistence::sqlite::framework_storage::reclaim_all_databases(1024);
        })
        .await
        {
            tracing::warn!(%error, "SQLite maintenance worker failed");
        }
    }
}

fn build_router_inner(state: AppState, remote_only: bool) -> Result<Router, AppBootstrapError> {
    let protected_routes = build_protected_routes(&state);
    if remote_only {
        return Ok(Router::new()
            .route("/api/v1/health", get(health))
            .route("/api/v1/readiness", get(readiness))
            .merge(crate::adapters::inbound::http::remote_access::identity_routes())
            .merge(protected_routes)
            .with_state(state.clone())
            // Global capability guard: covers every `/api/v1/*` and `/mcp/*`
            // route on this listener, including the remote-only routes that
            // are not part of `build_protected_routes`. Sits inside the CORS
            // and logging layers so its 403 responses still carry CORS headers
            // and are logged.
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                crate::adapters::inbound::http::capability_request_guard::require_capability_permission,
            ))
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                crate::adapters::inbound::http::remote_access::require_remote_token,
            ))
            .layer(axum::middleware::from_fn_with_state(
                state,
                crate::adapters::inbound::http::observability::log_application_request,
            ))
            .layer(remote_access_cors_layer())
            .layer(response_compression_layer()));
    }
    let profile_routes = build_profile_routes();
    let terminal_gateway = terminal_socket::TerminalSocketGateway::new(state.terminal.clone())
        .with_pty(state.agent_framework.pty());
    let (socket_layer, socket_io) = SocketIo::builder()
        .with_state(terminal_gateway)
        .max_payload(64 * 1024)
        .build_layer();
    terminal_socket::configure(&socket_io);

    Ok(Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/readiness", get(readiness))
        .merge(openapi_routes())
        .merge(crate::adapters::inbound::http::remote_access::routes())
        .merge(crate::adapters::inbound::http::remote_access::identity_routes())
        .merge(crate::adapters::inbound::http::external_accounts::callback_routes())
        .merge(profile_routes)
        .merge(
            mcp_transport_routes().route_layer(axum::middleware::from_fn_with_state(
                state.profiles.clone(),
                require_profile,
            )),
        )
        .merge(protected_routes)
        .merge(frontend_routes())
        .with_state(state.clone())
        .layer(socket_layer)
        // Global capability guard: the assembled router (not only
        // `build_protected_routes`) is wrapped so remote access, profiles,
        // MCP transport and every other `/api/v1/*` / `/mcp/*` route is
        // classified for capability-originated requests. Runs before
        // workspace scoping (the guard layer wraps all protected routes).
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::adapters::inbound::http::capability_request_guard::require_capability_permission,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::adapters::inbound::http::remote_access::require_remote_access,
        ))
        .layer(axum::middleware::from_fn_with_state(
            state,
            crate::adapters::inbound::http::observability::log_application_request,
        ))
        .layer(response_compression_layer()))
}

include!("app/builders.rs");

/// Compress API and frontend responses when the caller advertises support.
/// `DefaultPredicate` already skips SSE streams, images, gRPC and tiny bodies;
/// binary payloads that are already compressed are excluded as well.
fn response_compression_layer() -> tower_http::compression::CompressionLayer<
    impl tower_http::compression::predicate::Predicate,
> {
    use tower_http::compression::{
        CompressionLayer,
        predicate::{DefaultPredicate, NotForContentType, Predicate},
    };
    CompressionLayer::new().compress_when(
        DefaultPredicate::new()
            .and(NotForContentType::const_new("application/zip"))
            .and(NotForContentType::const_new("application/gzip"))
            .and(NotForContentType::const_new("application/octet-stream"))
            .and(NotForContentType::const_new("application/pdf"))
            .and(NotForContentType::const_new("video/"))
            .and(NotForContentType::const_new("audio/"))
            .and(NotForContentType::const_new("font/")),
    )
}

/// The mobile client sends bearer tokens and runs from a different origin when
/// previewed in a browser, so mirror the request origin instead of pinning a
/// host list. Credentials stay enabled for cookie-based WebView bootstrap.
fn remote_access_cors_layer() -> tower_http::cors::CorsLayer {
    use axum::http::{HeaderName, Method, header};
    tower_http::cors::CorsLayer::new()
        .allow_origin(tower_http::cors::AllowOrigin::mirror_request())
        .allow_methods([
            Method::GET,
            Method::HEAD,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([
            header::AUTHORIZATION,
            header::ACCEPT,
            header::ACCEPT_LANGUAGE,
            header::CONTENT_TYPE,
            header::RANGE,
            HeaderName::from_static("cache-control"),
            HeaderName::from_static("x-requested-with"),
            HeaderName::from_static("x-tron-access-token"),
            HeaderName::from_static("x-tron-pairing-token"),
            HeaderName::from_static("x-tron-host-operation"),
            HeaderName::from_static("x-tron-capability-pack"),
            HeaderName::from_static("x-assistant-code"),
        ])
        .allow_credentials(true)
        .max_age(std::time::Duration::from_secs(600))
}

pub mod telemetry;
