use std::sync::Arc;
use tempfile::TempDir;
use crate::{
    adapters::outbound::persistence::sqlite::{
        SqliteAgentManagementRepository, SqliteDirectoryRepository, SqliteWorkspaceRepository,
    },
    application::{
        agent::{AgentManagementService, FrameworkHost},
        directory::{DirectoryPicker, DirectoryService},
        workspace::WorkspaceService,
    },
    config::SystemAgentConfig,
    domain::{
        auth::AuthenticatedUser,
        session_import::{OnboardingAction, OnboardingStatus},
    },
    shared::id::SnowflakedSnowflakeIdProvider,
};

use super::SessionImportService;

struct NoopDirectoryPicker;

#[async_trait::async_trait]
impl DirectoryPicker for NoopDirectoryPicker {
    async fn pick(
        &self,
        _locale: &str,
    ) -> Result<Option<String>, crate::domain::directory::DirectoryError> {
        Ok(None)
    }
}

struct TestHarness {
    _dir: TempDir,
    service: SessionImportService,
}

impl TestHarness {
    async fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("tron.db");
        let db_url = db_path.to_string_lossy().into_owned();

        let host = FrameworkHost::persistent(&db_url, None);
        let _ = host.storage_framework().await.expect("storage framework");

        let id_provider: Arc<dyn crate::shared::id::SnowflakeIdProvider> =
            Arc::new(SnowflakedSnowflakeIdProvider::default());
        let workspaces = WorkspaceService::new(
            SqliteWorkspaceRepository::connect(&db_url).expect("workspace repo"),
        );
        let directories = DirectoryService::new(
            SqliteDirectoryRepository::connect(&db_url).expect("directory repo"),
            workspaces.clone(),
            NoopDirectoryPicker,
        );
        let system_agents = SystemAgentConfig {
            codex_command: "codex".into(),
            opencode_command: "opencode".into(),
            dsh_command: "dsh".into(),
        };
        let agent_management = AgentManagementService::new(
            SqliteAgentManagementRepository::connect(&db_url).expect("agent mgmt repo"),
            workspaces.clone(),
            &system_agents,
        );
        let service = SessionImportService::new(
            host.clone(),
            workspaces.clone(),
            directories,
            agent_management,
            id_provider,
        );

        Self {
            _dir: dir,
            service,
        }
    }
}

fn test_actor() -> AuthenticatedUser {
    AuthenticatedUser {
        user_code: "USER-TEST-1".into(),
        username: "tester".into(),
        display_name: "Tester".into(),
        email: "tester@example.com".into(),
        avatar_url: None,
    }
}

#[tokio::test]
async fn onboarding_auto_skips_when_empty_and_dismisses_when_present() {
    let harness = TestHarness::new().await;
    let status = harness
        .service
        .onboarding_status("USER-EMPTY")
        .await
        .expect("onboarding_status empty");
    assert!(!status.should_prompt);
    assert_eq!(status.status, OnboardingStatus::AutoSkipped);

    let pending = harness
        .service
        .onboarding_status("USER-FRESH")
        .await
        .expect("onboarding_status pending");
    assert!(!pending.should_prompt);
    assert_eq!(pending.status, OnboardingStatus::AutoSkipped);

    let dismissed = harness
        .service
        .onboarding_dismiss("USER-FRESH", OnboardingAction::Dismiss)
        .await
        .expect("dismiss");
    assert_eq!(dismissed, OnboardingStatus::Dismissed);
}

