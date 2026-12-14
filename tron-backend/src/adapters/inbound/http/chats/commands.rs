use super::{super::auth::RequestAuthContext, error_mapper::chat_error_response};
use crate::{
    app::AppState,
    response::{ApiResponse, EmptyData},
    shared::locale::SupportedLocale,
};
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use eliteforge_agent_capability_official_local_first::tools::RunningCommandRecord;
use serde::Deserialize;
use tron_i18n::t;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadOutputQuery {
    #[serde(default)]
    stdout_cursor: u64,
    #[serde(default)]
    stderr_cursor: u64,
}

fn ensure_session(state: &AppState, session_code: &str) -> Result<(), Response> {
    state
        .chats
        .get_session(session_code)
        .map_err(chat_error_response)?;
    Ok(())
}

fn unavailable(locale: SupportedLocale) -> Response {
    (
        StatusCode::NOT_FOUND,
        Json(ApiResponse::protocol_error(
            "101028001",
            t!("error.chat.terminal_unavailable", locale = locale),
        )),
    )
        .into_response()
}

pub async fn list(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session): Path<String>,
) -> Result<Json<ApiResponse<Vec<RunningCommandRecord>>>, Response> {
    ensure_session(&state, &session)?;
    let items = state.agent_framework.list_background_commands(&session);
    Ok(Json(ApiResponse::protocol_success(items)))
}

pub async fn stop(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path((session, task_id)): Path<(String, String)>,
) -> Result<Json<ApiResponse<EmptyData>>, Response> {
    ensure_session(&state, &session)?;
    let locale = SupportedLocale::from_raw(&auth.locale);
    state
        .agent_framework
        .command_tasks()
        .stop(&session, &task_id)
        .await
        .map_err(|_| unavailable(locale))?;
    Ok(Json(ApiResponse::protocol_success(EmptyData {})))
}

pub async fn output(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path((session, task_id)): Path<(String, String)>,
    Query(query): Query<ReadOutputQuery>,
) -> Result<Json<ApiResponse<eliteforge_agent_official_plugin_tools_local::CommandTaskOutput>>, Response> {
    ensure_session(&state, &session)?;
    let item = state.agent_framework.command_tasks().read_output(&session, &task_id, query.stdout_cursor, query.stderr_cursor, 32 * 1024).map_err(|_| unavailable(SupportedLocale::from_raw(&auth.locale)))?;
    Ok(Json(ApiResponse::protocol_success(item)))
}

pub async fn detach(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path((session, task_id)): Path<(String, String)>,
) -> Result<Json<ApiResponse<EmptyData>>, Response> {
    ensure_session(&state, &session)?;
    state.agent_framework.command_tasks().detach(&session, &task_id)
        .map_err(|_| unavailable(SupportedLocale::from_raw(&auth.locale)))?;
    state.agent_framework.detach_command(&session, &task_id);
    Ok(Json(ApiResponse::protocol_success(EmptyData {})))
}
