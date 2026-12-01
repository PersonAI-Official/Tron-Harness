use super::{super::auth::RequestAuthContext, error_mapper::chat_error_response};
use crate::{
    app::AppState,
    response::{ApiResponse, EmptyData},
    shared::locale::SupportedLocale,
};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use eliteforge_agent_capability_tools::RunningCommandRecord;
use tron_i18n::t;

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
    let items = state.agent_framework.command_tasks().list_running(&session);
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
