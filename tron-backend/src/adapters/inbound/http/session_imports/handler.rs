use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use tron_i18n::t;

use crate::{
    adapters::inbound::http::auth::RequestAuthContext,
    app::AppState,
    application::session_import::{
        SessionSelectionParam, StartImportJobCommand, WorkspaceMappingParam,
        service::error_code_and_message,
    },
    domain::{
        auth::AuthenticatedUser,
        session_import::SessionImportError,
    },
    response::{ApiResponse, EmptyData},
    shared::locale::SupportedLocale,
};

use super::dto::{
    CancelImportJobResponse, CreatedWorkspaceDto, DiscoverSessionItemDto, DiscoverSessionsRequest,
    DiscoverSessionsResponse, DiscoverSourceSummaryDto, DiscoverWorkspaceGroupDto,
    GetImportJobResponse, ImportJobItemDto, OnboardingDetectedSourceDto, OnboardingDismissRequest,
    OnboardingDismissResponse, OnboardingStatusResponse, StartImportJobRequest,
    StartImportJobResponse,
};

pub async fn onboarding_status(
    State(state): State<AppState>,
    auth: RequestAuthContext,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .session_imports
        .onboarding_status(&auth.user().user_code)
        .await
    {
        Ok(view) => Json(ApiResponse::success(OnboardingStatusResponse {
            should_prompt: view.should_prompt,
            status: view.status,
            detected_sources: view
                .detected_sources
                .into_iter()
                .map(|s| OnboardingDetectedSourceDto {
                    provider: s.provider,
                    available: s.available,
                    root_path: s.root_path,
                    workspace_count: s.workspace_count,
                    session_count: s.session_count,
                })
                .collect(),
        }))
        .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

pub async fn onboarding_dismiss(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    request: Result<Json<OnboardingDismissRequest>, JsonRejection>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    let Json(body) = match request {
        Ok(body) => body,
        Err(_) => return invalid_request(locale),
    };
    match state
        .session_imports
        .onboarding_dismiss(&auth.user().user_code, body.action)
        .await
    {
        Ok(status) => {
            Json(ApiResponse::success(OnboardingDismissResponse { status })).into_response()
        }
        Err(error) => error_response(&error, locale),
    }
}

pub async fn discover(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    request: Result<Json<DiscoverSessionsRequest>, JsonRejection>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    let Json(body) = match request {
        Ok(body) => body,
        Err(_) => return invalid_request(locale),
    };
    match state
        .session_imports
        .discover(body.workspace_code.as_deref(), body.providers)
        .await
    {
        Ok(result) => Json(ApiResponse::success(DiscoverSessionsResponse {
            workspace_code: result.workspace_code,
            sources: result
                .sources
                .into_iter()
                .map(|s| DiscoverSourceSummaryDto {
                    provider: s.provider,
                    available: s.available,
                    root_path: s.root_path,
                    workspace_count: s.workspace_count,
                    session_count: s.session_count,
                    error: s.error,
                })
                .collect(),
            workspace_groups: result
                .workspace_groups
                .into_iter()
                .map(|g| DiscoverWorkspaceGroupDto {
                    group_key: g.group_key,
                    display_name: g.display_name,
                    canonical_path: g.canonical_path,
                    is_default_bucket: g.is_default_bucket,
                    providers: g.providers,
                    suggested_mode: g.suggested_mode,
                    matched_directory_code: g.matched_directory_code,
                    can_register: g.can_register,
                    sessions: g
                        .sessions
                        .into_iter()
                        .map(|item| DiscoverSessionItemDto {
                            external_session_id: item.external_session_id,
                            provider: item.provider,
                            title: item.title,
                            turn_count: item.turn_count,
                            created_at: item.created_at,
                            updated_at: item.updated_at,
                            cwd: item.cwd,
                            already_imported: item.already_imported,
                            existing_tron_session_code: item.existing_tron_session_code,
                        })
                        .collect(),
                })
                .collect(),
        }))
        .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

pub async fn start_job(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    request: Result<Json<StartImportJobRequest>, JsonRejection>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    let Json(body) = match request {
        Ok(body) => body,
        Err(_) => return invalid_request(locale),
    };

    let actor = AuthenticatedUser {
        user_code: auth.user().user_code.clone(),
        username: auth.user().username.clone(),
        display_name: auth.user().display_name.clone(),
        email: auth.user().email.clone(),
        avatar_url: auth.user().avatar_url.clone(),
    };

    let command = StartImportJobCommand {
        workspace_code: body.workspace_code.trim().to_owned(),
        workspace_mappings: body
            .workspace_mappings
            .into_iter()
            .map(|m| WorkspaceMappingParam {
                group_key: m.group_key,
                mode: m.mode,
                name: m.name,
                path: m.path,
                target_directory_code: m.target_directory_code,
            })
            .collect(),
        selections: body
            .selections
            .into_iter()
            .map(|s| SessionSelectionParam {
                provider: s.provider,
                external_session_id: s.external_session_id,
                group_key: s.group_key,
            })
            .collect(),
        duplicate_policy: body.duplicate_policy,
    };

    match state
        .session_imports
        .start_job(actor, command, locale)
        .await
    {
        Ok((job_id, total)) => (
            StatusCode::ACCEPTED,
            Json(ApiResponse::success(StartImportJobResponse {
                job_id,
                total,
            })),
        )
            .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

pub async fn get_job(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(job_id): Path<String>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .session_imports
        .get_job(&auth.user().user_code, &job_id)
        .await
    {
        Ok(snapshot) => Json(ApiResponse::success(GetImportJobResponse {
            job_id: snapshot.job_id,
            status: snapshot.status,
            processed: snapshot.processed,
            total: snapshot.total,
            succeeded: snapshot.succeeded,
            skipped: snapshot.skipped,
            failed: snapshot.failed,
            current_title: snapshot.current_title,
            reused_workspace_count: snapshot.reused_workspace_count,
            created_workspaces: snapshot
                .created_workspaces
                .into_iter()
                .map(|w| CreatedWorkspaceDto {
                    group_key: w.group_key,
                    directory_code: w.directory_code,
                    name: w.name,
                })
                .collect(),
            items: snapshot
                .items
                .into_iter()
                .map(|item| ImportJobItemDto {
                    provider: item.provider,
                    external_session_id: item.external_session_id,
                    title: item.title,
                    status: item.status,
                    tron_session_code: item.tron_session_code,
                    tron_workspace_code: item.tron_workspace_code,
                    bound_agent_code: item.bound_agent_code,
                    error_code: item.error_code,
                    error_message: item.error_message,
                })
                .collect(),
        }))
        .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

pub async fn cancel_job(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(job_id): Path<String>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .session_imports
        .cancel_job(&auth.user().user_code, &job_id)
        .await
    {
        Ok(cancelled) => {
            Json(ApiResponse::success(CancelImportJobResponse { cancelled })).into_response()
        }
        Err(error) => error_response(&error, locale),
    }
}

fn invalid_request(locale: SupportedLocale) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(ApiResponse::<EmptyData>::error(
            "SESSION_IMPORT_INVALID_REQUEST",
            t!("error.session_import.invalid_request", locale = locale),
        )),
    )
        .into_response()
}

fn error_response(error: &SessionImportError, locale: SupportedLocale) -> Response {
    let status = match error {
        SessionImportError::InvalidRequest
        | SessionImportError::EmptySelection
        | SessionImportError::WorkspaceNameRequired
        | SessionImportError::MappingMissing
        | SessionImportError::WorkspacePathUnavailable => StatusCode::BAD_REQUEST,
        SessionImportError::JobNotFound
        | SessionImportError::WorkspaceNotFound
        | SessionImportError::SpaceNotFound
        | SessionImportError::SessionNotFound(_) => StatusCode::NOT_FOUND,
        SessionImportError::AlreadyImported => StatusCode::CONFLICT,
        SessionImportError::SourceUnavailable(_) | SessionImportError::Cancelled => {
            StatusCode::UNPROCESSABLE_ENTITY
        }
        SessionImportError::StorageFailure(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let (code, message) = error_code_and_message(error, locale);
    (status, Json(ApiResponse::<EmptyData>::error(code, message))).into_response()
}
