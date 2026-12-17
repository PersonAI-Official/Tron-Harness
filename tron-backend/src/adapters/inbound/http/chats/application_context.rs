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
    domain::agent::AgentExecutionScope,
    response::ApiResponse,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDirectoryContextRequest {
    session_code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWorkspacesRequest {
    session_code: Option<String>,
    workspace_code: Option<String>,
    directory_code: Option<String>,
    project_code: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDirectoryContextResponseDto {
    project_code: Option<String>,
    working_directory: Option<String>,
    working_directory_info: Option<SessionDirectoryContextResponse>,
    directories: Vec<SessionDirectoryItemResponse>,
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

fn build_session_directory_context_response(
    scope: AgentExecutionScope,
    workspaces: Vec<SessionWorkspace>,
    inspector: &dyn ApplicationDirectoryInspector,
) -> SessionDirectoryContextResponseDto {
    let mut directories: Vec<SessionDirectoryItemResponse> = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();
    let mut push_dir =
        |name: String, path: String, directory_code: Option<String>, is_primary: bool| {
            let trimmed = path.trim();
            if trimmed.is_empty() || !seen_paths.insert(trimmed.to_owned()) {
                return;
            }
            let (branch_name, head_commit, worktree_path, is_worktree, status, subdirectories) = {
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
                            let child_name = if child.name.trim().is_empty() {
                                std::path::Path::new(&child_path)
                                    .file_name()
                                    .and_then(|value| value.to_str())
                                    .unwrap_or(&child_path)
                                    .to_owned()
                            } else {
                                child.name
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
        push_dir(ws.name, ws.path, ws.directory_code, primary);
    }
    if let Some(local_dir) = scope.local_directory.as_deref() {
        push_dir(String::new(), local_dir.to_owned(), None, true);
    }
    for dir in &scope.allowed_local_directories {
        let primary = scope.local_directory.as_deref() == Some(dir.as_str());
        push_dir(String::new(), dir.clone(), None, primary);
    }
    directories.sort_by_key(|item| !item.is_primary);

    let working_directory_info = scope.local_directory.as_deref().map(|dir| {
        if let Some(entry) = directories.iter().find(|item| item.path == dir) {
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
    SessionDirectoryContextResponseDto {
        project_code: scope.project_code,
        working_directory: scope.local_directory,
        working_directory_info,
        directories,
    }
}

fn flatten_directory_context_workspaces(
    context: &SessionDirectoryContextResponseDto,
) -> Vec<SessionWorkspace> {
    let mut result = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push =
        |name: String, path: String, directory_code: Option<String>, is_primary: bool| {
            let trimmed = path.trim();
            if trimmed.is_empty() || !seen.insert(trimmed.to_owned()) {
                return;
            }
            result.push(SessionWorkspace {
                name,
                path: trimmed.to_owned(),
                directory_code,
                is_primary,
            });
        };

    if !context.directories.is_empty() {
        for dir in &context.directories {
            push(
                dir.name.clone(),
                dir.path.clone(),
                dir.directory_code.clone(),
                dir.is_primary,
            );
            for sub in &dir.subdirectories {
                push(
                    sub.name.clone(),
                    sub.path.clone(),
                    dir.directory_code.clone(),
                    false,
                );
            }
        }
    } else if let Some(path) = context
        .working_directory_info
        .as_ref()
        .and_then(|info| info.working_directory.as_deref())
        .or(context.working_directory.as_deref())
    {
        let trimmed = path.trim();
        if !trimmed.is_empty() {
            let name = std::path::Path::new(trimmed)
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or(trimmed)
                .to_owned();
            push(name, trimmed.to_owned(), None, true);
        }
    }

    result
}

pub async fn get_session_directory_context(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Query(request): Query<SessionDirectoryContextRequest>,
) -> Result<Json<ApiResponse<SessionDirectoryContextResponseDto>>, Response> {
    let context = crate::app::telemetry::spawn_blocking_traced(move || {
        let scope = state.chats.session_execution_scope(&request.session_code)?;
        let workspaces = state
            .chats
            .session_workspaces(&request.session_code)
            .unwrap_or_default();
        Ok::<_, crate::domain::chat::ChatError>(build_session_directory_context_response(
            scope,
            workspaces,
            &GitApplicationDirectoryInspector,
        ))
    })
    .await
    .map_err(|_| chat_error_response(crate::domain::chat::ChatError::StorageFailure))?
    .map_err(chat_error_response)?;
    Ok(Json(ApiResponse::protocol_success(context)))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWorkspacesResponse {
    workspaces: Vec<SessionWorkspace>,
}

pub async fn get_session_workspaces(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Query(request): Query<SessionWorkspacesRequest>,
) -> Result<Json<ApiResponse<SessionWorkspacesResponse>>, Response> {
    let user_code = auth.user().user_code.clone();
    let workspaces = crate::app::telemetry::spawn_blocking_traced(move || {
        if let Some(session_code) = request
            .session_code
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
        {
            let scope = state.chats.session_execution_scope(session_code)?;
            let workspaces = state
                .chats
                .session_workspaces(session_code)
                .unwrap_or_default();
            let context = build_session_directory_context_response(
                scope,
                workspaces,
                &GitApplicationDirectoryInspector,
            );
            return Ok::<_, crate::domain::chat::ChatError>(flatten_directory_context_workspaces(
                &context,
            ));
        }

        let mut base_workspaces = Vec::new();
        if let (Some(directory_code), Some(workspace_code)) = (
            request
                .directory_code
                .as_deref()
                .map(str::trim)
                .filter(|code| !code.is_empty()),
            request
                .workspace_code
                .as_deref()
                .map(str::trim)
                .filter(|code| !code.is_empty()),
        ) {
            if let Ok(directory) = state.directories.resolve(workspace_code, directory_code)
                && std::path::Path::new(&directory.canonical_path).is_dir()
            {
                base_workspaces.push(SessionWorkspace {
                    name: directory.display_name,
                    path: directory.canonical_path,
                    directory_code: Some(directory.directory_code),
                    is_primary: true,
                });
            }
        } else if let Some(project_code) = request
            .project_code
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
        {
            if let Ok(memo) = state.topics.get(&user_code, project_code) {
                for reference in memo.references {
                    if reference.kind == crate::domain::topic::TopicReferenceKind::Directory
                        && reference.available
                        && let Some(path) = reference.directory_path
                        && std::path::Path::new(&path).is_dir()
                    {
                        let is_primary = base_workspaces.is_empty();
                        base_workspaces.push(SessionWorkspace {
                            name: reference.label,
                            path,
                            directory_code: Some(reference.target_code),
                            is_primary,
                        });
                    }
                }
            }
        }

        if base_workspaces.is_empty() {
            return Ok(Vec::new());
        }
        let context = build_session_directory_context_response(
            AgentExecutionScope::default(),
            base_workspaces,
            &GitApplicationDirectoryInspector,
        );
        Ok(flatten_directory_context_workspaces(&context))
    })
    .await
    .map_err(|_| chat_error_response(crate::domain::chat::ChatError::StorageFailure))?
    .map_err(chat_error_response)?;
    Ok(Json(ApiResponse::protocol_success(
        SessionWorkspacesResponse { workspaces },
    )))
}
