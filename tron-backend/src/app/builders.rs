fn build_workspace_service(database_url: &str, event_bus: EventBusHandle) -> WorkspaceService {
    let repository = SqliteWorkspaceRepository::connect(database_url)
        .expect("workspace SQLite repository should initialize");
    WorkspaceService::with_event_bus(repository, event_bus)
}

fn build_project_service(
    database_url: &str,
    workspaces: WorkspaceService,
) -> ProjectService {
    let repository = SqliteProjectRepository::connect(database_url)
        .expect("project SQLite repository should initialize");
    ProjectService::new(repository, workspaces).with_directory_inspector(Arc::new(
        crate::adapters::outbound::application_directory::GitApplicationDirectoryInspector,
    ))
}

fn build_task_service(
    database_url: &str,
    workspaces: WorkspaceService,
    profiles: crate::application::profile::ProfileRegistryService,
    event_bus: EventBusHandle,
) -> TaskService {
    let repository = SqliteTaskRepository::connect(database_url)
        .expect("task SQLite repository should initialize");
    TaskService::with_event_bus(repository, workspaces, event_bus).with_profiles(profiles)
}

fn build_automation_service(
    database_url: &str,
    workspaces: WorkspaceService,
    profiles: crate::application::profile::ProfileRegistryService,
    event_bus: EventBusHandle,
) -> AutomationService {
    let repository = SqliteAutomationRepository::connect(database_url)
        .expect("automation SQLite repository should initialize");
    AutomationService::with_event_bus(repository, workspaces, event_bus).with_profiles(profiles)
}

fn build_variable_service(
    database_url: &str,
    workspaces: WorkspaceService,
) -> VariableService {
    let repository = SqliteVariableRepository::connect(database_url)
        .expect("variable SQLite repository should initialize");
    let cipher = VariableCipherProvider::from_master_key_store(database_url);
    VariableService::new(repository, workspaces, cipher)
}

fn build_resource_service(
    database_url: &str,
    workspaces: WorkspaceService,
    config: &AppConfig,
    event_bus: EventBusHandle,
) -> ResourceService {
    let repository = SqliteResourceRepository::connect(database_url)
        .expect("resource SQLite repository should initialize");
    let storage_profiles = config
        .resource
        .storage
        .profiles
        .iter()
        .map(|(profile_code, profile)| {
            let storage: Arc<dyn ObjectStorage> = match profile {
                ResourceStorageProfile::Local(profile) => Arc::new(
                    LocalObjectStorage::new(&profile.root)
                        .expect("local resource storage should initialize"),
                ),
                ResourceStorageProfile::S3(profile) => Arc::new(
                    S3ObjectStorage::from_config(profile)
                        .expect("s3 resource storage should initialize"),
                ),
            };
            (profile_code.clone(), storage)
        })
        .collect::<BTreeMap<_, _>>();
    ResourceService::with_event_bus(
        repository,
        workspaces,
        config.resource.clone(),
        storage_profiles,
        event_bus,
    )
    .expect("resource service should initialize")
    .with_profile_scope()
}

fn build_navigation_service(database_url: &str, max_depth: usize) -> NavigationService {
    let repository = SqliteNavigationRepository::connect(database_url)
        .expect("navigation SQLite repository should initialize");
    NavigationService::new(repository, max_depth)
}

fn build_mcp_service(
    database_url: &str,
    workspaces: WorkspaceService,
    variables: VariableService,
    runtime_http_client: reqwest::Client,
) -> McpService {
    let repository = SqliteMcpRepository::connect(database_url)
        .expect("MCP SQLite repository should initialize");
    McpService::new(repository, workspaces, variables, runtime_http_client)
}

fn build_skill_registry_service(database_url: &str, registry_root: &str) -> SkillRegistryService {
    let repository = SqliteSkillRegistryRepository::connect(database_url)
        .expect("skill registry SQLite repository should initialize");
    SkillRegistryService::new(repository, registry_root)
}

fn build_model_service(providers: ModelProviderService) -> ModelService {
    ModelService::new(providers)
}

fn build_model_provider_service(
    database_url: &str,
    variables: VariableService,
    profile_id: &str,
) -> crate::application::model_provider::ModelProviderService {
    crate::application::model_provider::ModelProviderService::connect(
        database_url,
        variables.cipher(),
        profile_id,
    )
    .expect("model provider SQLite repository should initialize")
}

fn build_prompt_service(
    database_url: &str,
    variables: VariableService,
    id_provider: Arc<dyn IdGenerator>,
) -> PromptService {
    let repository = SqlitePromptRepository::connect(database_url)
        .expect("prompt SQLite repository should initialize");
    let service = PromptService::new(repository, variables, id_provider);
    service
        .retire_removed_builtins()
        .expect("retired bundled prompts should be removed");
    if should_seed_builtin_prompts(database_url) {
        service
            .bootstrap_builtins()
            .expect("bundled prompt catalog should initialize");
    }
    service
}

fn should_seed_builtin_prompts(database_url: &str) -> bool {
    match std::env::var("TRON_PROMPT_SEED_BUILTINS") {
        Ok(value) if value.eq_ignore_ascii_case("false") || value == "0" => false,
        Ok(_) => true,
        Err(_) => {
            let path = std::path::Path::new(database_url);
            database_url != ":memory:"
                && !database_url.starts_with("file:")
                && !path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("tron-"))
        }
    }
}

fn build_agent_management_service(
    database_url: &str,
    workspaces: WorkspaceService,
    system_agents: &crate::config::SystemAgentConfig,
) -> AgentManagementService {
    let repository = SqliteAgentManagementRepository::connect(database_url)
        .expect("agent management SQLite repository should initialize");
    AgentManagementService::new(repository, workspaces, system_agents)
}

/// Delivers MCP background notices (OAuth/pack auto-detection) through the
/// PersonAI notice center so users see them with the other platform notices.
struct AssistantMcpNotificationSink {
    assistants: crate::application::assistant::AssistantService,
}

impl crate::application::mcp::McpNotificationSink for AssistantMcpNotificationSink {
    fn notify(
        &self,
        notification: crate::application::mcp::McpNotification,
    ) -> Result<(), String> {
        self.assistants
            .notify(crate::application::assistant::NotificationInput {
                dedup_key: notification.dedup_key,
                assistant_code: None,
                title: notification.title,
                body: notification.body,
                category: notification.category,
                target: notification.target,
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn resolve_by_prefix(&self, prefix: &str) -> Result<(), String> {
        self.assistants
            .resolve_notifications_by_dedup_prefix(prefix)
            .map_err(|error| error.to_string())
    }
}
