use axum::{
    Json,
    extract::{Query, State},
    response::Response,
};
use serde::{Deserialize, Serialize};

use super::{super::auth::RequestAuthContext, error_mapper::chat_error_response};
use crate::{
    adapters::outbound::application_directory::GitApplicationDirectoryInspector,
    app::AppState,
    application::{chat::SessionWorkspace, project::ApplicationDirectoryInspector},
    domain::{agent::AgentExecutionScope, app::AppStatus},
    response::ApiResponse,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionApplicationsRequest {
    session_code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionApplicationsResponse {
    project_code: Option<String>,
    primary_app_code: Option<String>,
    working_directory: Option<String>,
    working_directory_info: Option<SessionDirectoryContextResponse>,
    directories: Vec<SessionDirectoryItemResponse>,
    applications: Vec<SessionApplicationResponse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionSubdirectoryResponse {
    name: String,
    path: String,
    branch_name: Option<String>,
    head_commit: Option<String>,
    worktree_path: Option<String>,
    is_worktree: bool,
    status: crate::domain::agent::ApplicationDirectoryStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionDirectoryItemResponse {
    name: String,
    path: String,
    directory_code: Option<String>,
    app_code: Option<String>,
    is_primary: bool,
    branch_name: Option<String>,
    head_commit: Option<String>,
    worktree_path: Option<String>,
    is_worktree: bool,
    status: crate::domain::agent::ApplicationDirectoryStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    subdirectories: Vec<SessionSubdirectoryResponse>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionDirectoryContextResponse {
    configured_directory: String,
    working_directory: Option<String>,
    repository_root: Option<String>,
    branch_name: Option<String>,
    head_commit: Option<String>,
    worktree_path: Option<String>,
    is_worktree: bool,
    status: crate::domain::agent::ApplicationDirectoryStatus,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionApplicationResponse {
    app_code: String,
    app_name: String,
    is_primary: bool,
    configured_directory: String,
    working_directory: Option<String>,
    repository_root: Option<String>,
    branch_name: Option<String>,
    head_commit: Option<String>,
    worktree_path: Option<String>,
    is_worktree: bool,
    status: crate::domain::agent::ApplicationDirectoryStatus,
}

fn build_session_applications_response(
    scope: AgentExecutionScope,
    workspaces: Vec<SessionWorkspace>,
    inspector: &dyn ApplicationDirectoryInspector,
) -> SessionApplicationsResponse {
    let applications: Vec<SessionApplicationResponse> = scope
        .applications
        .into_iter()
        .map(|app| SessionApplicationResponse {
            app_code: app.app_code,
            app_name: app.app_name,
            is_primary: app.is_primary,
            configured_directory: app.configured_directory,
            working_directory: app.working_directory,
            repository_root: app.repository_root,
            branch_name: app.branch_name,
            head_commit: app.head_commit,
            worktree_path: app.worktree_path,
            is_worktree: app.is_worktree,
            status: app.status,
        })
        .collect();

    let mut directories: Vec<SessionDirectoryItemResponse> = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    let mut push_dir = |name: String,
                        path: String,
                        directory_code: Option<String>,
                        app_code: Option<String>,
                        is_primary: bool| {
        let trimmed = path.trim();
        if trimmed.is_empty() || !seen_paths.insert(trimmed.to_owned()) {
            return;
        }
        let matched_app = applications.iter().find(|app| {
            app.working_directory.as_deref() == Some(trimmed) || app.configured_directory == trimmed
        });
        let (branch_name, head_commit, worktree_path, is_worktree, status, subdirectories) =
            if let Some(app) = matched_app {
                (
                    app.branch_name.clone(),
                    app.head_commit.clone(),
                    app.worktree_path.clone(),
                    app.is_worktree,
                    app.status.clone(),
                    Vec::new(),
                )
            } else {
                let inspected = inspector.inspect(trimmed);
                let subdirectories = if inspected.status
                    == crate::domain::agent::ApplicationDirectoryStatus::NotGit
                {
                    inspector
                        .list_child_git_directories(trimmed)
                        .into_iter()
                        .filter_map(|child| {
                            let child_path = child
                                .working_directory
                                .unwrap_or(child.configured_directory);
                            let child_name = if child.app_name.trim().is_empty() {
                                std::path::Path::new(&child_path)
                                    .file_name()
                                    .and_then(|value| value.to_str())
                                    .unwrap_or(&child_path)
                                    .to_owned()
                            } else {
                                child.app_name
                            };
                            Some(SessionSubdirectoryResponse {
                                name: child_name,
                                path: child_path,
                                branch_name: child.branch_name,
                                head_commit: child.head_commit,
                                worktree_path: child.worktree_path,
                                is_worktree: child.is_worktree,
                                status: child.status,
                            })
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                (
                    inspected.branch_name,
                    inspected.head_commit,
                    inspected.worktree_path,
                    inspected.is_worktree,
                    inspected.status,
                    subdirectories,
                )
            };
        let display_name = if name.trim().is_empty() {
            std::path::Path::new(trimmed)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or(trimmed)
                .to_owned()
        } else {
            name
        };
        directories.push(SessionDirectoryItemResponse {
            name: display_name,
            path: trimmed.to_owned(),
            directory_code,
            app_code,
            is_primary,
            branch_name,
            head_commit,
            worktree_path,
            is_worktree,
            status,
            subdirectories,
        });
    };

    for ws in workspaces {
        let primary = ws.is_primary || scope.local_directory.as_deref() == Some(ws.path.as_str());
        push_dir(ws.name, ws.path, ws.directory_code, ws.app_code, primary);
    }
    if let Some(local_dir) = scope.local_directory.as_deref() {
        push_dir(String::new(), local_dir.to_owned(), None, None, true);
    }
    for dir in &scope.allowed_local_directories {
        let primary = scope.local_directory.as_deref() == Some(dir.as_str());
        push_dir(String::new(), dir.clone(), None, None, primary);
    }
    directories.sort_by_key(|item| !item.is_primary);

    let working_directory_info = scope.local_directory.as_deref().map(|dir| {
        if let Some(app) = applications.iter().find(|app| {
            app.working_directory.as_deref() == Some(dir) || app.configured_directory == dir
        }) {
            SessionDirectoryContextResponse {
                configured_directory: app.configured_directory.clone(),
                working_directory: app.working_directory.clone(),
                repository_root: app.repository_root.clone(),
                branch_name: app.branch_name.clone(),
                head_commit: app.head_commit.clone(),
                worktree_path: app.worktree_path.clone(),
                is_worktree: app.is_worktree,
                status: app.status.clone(),
            }
        } else if let Some(entry) = directories.iter().find(|item| item.path == dir) {
            SessionDirectoryContextResponse {
                configured_directory: entry.path.clone(),
                working_directory: Some(entry.path.clone()),
                repository_root: Some(entry.path.clone()),
                branch_name: entry.branch_name.clone(),
                head_commit: entry.head_commit.clone(),
                worktree_path: entry.worktree_path.clone(),
                is_worktree: entry.is_worktree,
                status: entry.status.clone(),
            }
        } else {
            let inspected = inspector.inspect(dir);
            SessionDirectoryContextResponse {
                configured_directory: inspected.configured_directory,
                working_directory: inspected.working_directory,
                repository_root: inspected.repository_root,
                branch_name: inspected.branch_name,
                head_commit: inspected.head_commit,
                worktree_path: inspected.worktree_path,
                is_worktree: inspected.is_worktree,
                status: inspected.status,
            }
        }
    });
    SessionApplicationsResponse {
        project_code: scope.project_code,
        primary_app_code: scope.app_code,
        working_directory: scope.local_directory,
        working_directory_info,
        directories,
        applications,
    }
}

pub async fn get_session_applications(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Query(request): Query<SessionApplicationsRequest>,
) -> Result<Json<ApiResponse<SessionApplicationsResponse>>, Response> {
    let (scope, workspaces) = crate::app::telemetry::spawn_blocking_traced(move || {
        let scope = state.chats.session_execution_scope(&request.session_code)?;
        let workspaces = state
            .chats
            .session_workspaces(&request.session_code)
            .unwrap_or_default();
        Ok::<_, crate::domain::chat::ChatError>((scope, workspaces))
    })
    .await
    .map_err(|_| chat_error_response(crate::domain::chat::ChatError::StorageFailure))?
    .map_err(chat_error_response)?;
    Ok(Json(ApiResponse::protocol_success(
        build_session_applications_response(scope, workspaces, &GitApplicationDirectoryInspector),
    )))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWorkspacesResponse {
    workspaces: Vec<SessionWorkspace>,
}

pub async fn get_session_workspaces(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Query(request): Query<SessionApplicationsRequest>,
) -> Result<Json<ApiResponse<SessionWorkspacesResponse>>, Response> {
    let workspaces = crate::app::telemetry::spawn_blocking_traced(move || {
        let mut workspaces = state.chats.session_workspaces(&request.session_code)?;
        if workspaces.is_empty()
            && let Ok(session) = state.chats.get_session(&request.session_code)
            && let Some(app_code) = session.app_code.as_deref()
            && let Ok(app) = state.apps.get_app(app_code)
            && app.status == AppStatus::Active
            && !app.local_directory.trim().is_empty()
            && std::path::Path::new(&app.local_directory).is_dir()
        {
            let resolved = std::fs::canonicalize(&app.local_directory)
                .unwrap_or_else(|_| std::path::PathBuf::from(&app.local_directory));
            workspaces.push(SessionWorkspace {
                name: app.name,
                path: resolved.to_string_lossy().into_owned(),
                directory_code: None,
                app_code: Some(app.app_code),
                is_primary: true,
            });
        }
        Ok(workspaces)
    })
    .await
    .map_err(|_| chat_error_response(crate::domain::chat::ChatError::StorageFailure))?
    .map_err(chat_error_response)?;
    Ok(Json(ApiResponse::protocol_success(
        SessionWorkspacesResponse { workspaces },
    )))
}

#[cfg(test)]
mod tests {
    use super::build_session_applications_response;
    use crate::{
        application::{chat::SessionWorkspace, project::ApplicationDirectoryInspector},
        domain::agent::{
            AgentExecutionScope, ApplicationDirectoryContext, ApplicationDirectoryStatus,
        },
    };

    struct StubInspector;
    impl ApplicationDirectoryInspector for StubInspector {
        fn inspect(&self, directory: &str) -> ApplicationDirectoryContext {
            ApplicationDirectoryContext {
                app_code: String::new(),
                app_name: String::new(),
                is_primary: false,
                configured_directory: directory.into(),
                working_directory: Some(directory.into()),
                repository_root: Some(directory.into()),
                branch_name: Some("feat/overview".into()),
                head_commit: Some("1234567890abcdef".into()),
                worktree_path: Some(directory.into()),
                is_worktree: true,
                status: ApplicationDirectoryStatus::Ready,
            }
        }
    }

    #[test]
    fn standalone_working_directory_populates_git_info() {
        let scope = AgentExecutionScope {
            local_directory: Some("/tmp/repo".into()),
            ..Default::default()
        };
        let response = build_session_applications_response(scope, Vec::new(), &StubInspector);
        let info = response.working_directory_info.expect("working directory info");
        assert_eq!(info.branch_name.as_deref(), Some("feat/overview"));
        assert!(info.is_worktree);
        assert_eq!(info.status, ApplicationDirectoryStatus::Ready);
        assert_eq!(response.directories.len(), 1);
        assert_eq!(response.directories[0].name, "repo");
    }

    #[test]
    fn matching_application_reuses_existing_directory_info() {
        let scope = AgentExecutionScope {
            local_directory: Some("/tmp/app".into()),
            applications: vec![ApplicationDirectoryContext {
                app_code: "app-1".into(),
                app_name: "App One".into(),
                is_primary: true,
                configured_directory: "/tmp/app".into(),
                working_directory: Some("/tmp/app".into()),
                repository_root: Some("/tmp/app".into()),
                branch_name: Some("main".into()),
                head_commit: Some("abcdef12".into()),
                worktree_path: None,
                is_worktree: false,
                status: ApplicationDirectoryStatus::Ready,
            }],
            ..Default::default()
        };
        let response = build_session_applications_response(scope, Vec::new(), &StubInspector);
        let info = response.working_directory_info.expect("working directory info");
        assert_eq!(info.branch_name.as_deref(), Some("main"));
        assert!(!info.is_worktree);
        assert_eq!(response.directories.len(), 1);
        assert_eq!(response.directories[0].branch_name.as_deref(), Some("main"));
    }

    #[test]
    fn topic_with_multiple_workspaces_lists_all_directories_with_primary_first() {
        let scope = AgentExecutionScope {
            project_code: Some("topic-1".into()),
            local_directory: Some("/tmp/axiom-agent".into()),
            allowed_local_directories: vec![
                "/tmp/poseidon".into(),
                "/tmp/axiom-agent".into(),
            ],
            ..Default::default()
        };
        let workspaces = vec![
            SessionWorkspace {
                name: "axiom-agent".into(),
                path: "/tmp/axiom-agent".into(),
                directory_code: Some("dir-1".into()),
                app_code: None,
                is_primary: true,
            },
            SessionWorkspace {
                name: "poseidon".into(),
                path: "/tmp/poseidon".into(),
                directory_code: Some("dir-2".into()),
                app_code: None,
                is_primary: false,
            },
        ];
        let response = build_session_applications_response(scope, workspaces, &StubInspector);
        assert_eq!(response.directories.len(), 2);
        assert_eq!(response.directories[0].name, "axiom-agent");
        assert!(response.directories[0].is_primary);
        assert_eq!(response.directories[1].name, "poseidon");
        assert!(!response.directories[1].is_primary);
    }

    #[test]
    fn non_git_parent_directory_discovers_child_git_repositories() {
        struct ParentStubInspector;
        impl ApplicationDirectoryInspector for ParentStubInspector {
            fn inspect(&self, directory: &str) -> ApplicationDirectoryContext {
                ApplicationDirectoryContext {
                    app_code: String::new(),
                    app_name: String::new(),
                    is_primary: false,
                    configured_directory: directory.into(),
                    working_directory: Some(directory.into()),
                    repository_root: None,
                    branch_name: None,
                    head_commit: None,
                    worktree_path: None,
                    is_worktree: false,
                    status: ApplicationDirectoryStatus::NotGit,
                }
            }
            fn list_child_git_directories(&self, _directory: &str) -> Vec<ApplicationDirectoryContext> {
                vec![ApplicationDirectoryContext {
                    app_code: String::new(),
                    app_name: "poseidon-backend".into(),
                    is_primary: false,
                    configured_directory: "/tmp/poseidon/poseidon-backend".into(),
                    working_directory: Some("/tmp/poseidon/poseidon-backend".into()),
                    repository_root: Some("/tmp/poseidon/poseidon-backend".into()),
                    branch_name: Some("main".into()),
                    head_commit: Some("abcdef12".into()),
                    worktree_path: None,
                    is_worktree: false,
                    status: ApplicationDirectoryStatus::Ready,
                }]
            }
        }
        let workspaces = vec![SessionWorkspace {
            name: "poseidon".into(),
            path: "/tmp/poseidon".into(),
            directory_code: Some("dir-p".into()),
            app_code: None,
            is_primary: false,
        }];
        let response = build_session_applications_response(
            AgentExecutionScope::default(),
            workspaces,
            &ParentStubInspector,
        );
        assert_eq!(response.directories.len(), 1);
        assert_eq!(response.directories[0].subdirectories.len(), 1);
        assert_eq!(response.directories[0].subdirectories[0].name, "poseidon-backend");
        assert_eq!(response.directories[0].subdirectories[0].branch_name.as_deref(), Some("main"));
    }
}
