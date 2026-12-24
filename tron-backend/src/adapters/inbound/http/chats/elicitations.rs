//! Chat-scoped in-flight MCP elicitation channel.
//!
//! Pending prompts are listed for reconnect recovery and answered with
//! accept/decline/cancel. The waiting MCP client handler resumes the same open
//! `tools/call` stream with the returned decision.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tron_i18n::t;

use crate::{
    adapters::inbound::http::auth::RequestAuthContext,
    app::AppState,
    application::mcp::{
        McpElicitationDecision, McpElicitationRequestMode, McpElicitationRespondError,
        McpPendingElicitationView, validate_elicitation_content,
    },
    response::ApiResponse,
    shared::locale::SupportedLocale,
};

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum McpElicitationUserAction {
    Accept,
    Decline,
    Cancel,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpElicitationRespondRequest {
    pub action: McpElicitationUserAction,
    #[serde(default)]
    pub content: Option<Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct McpPendingElicitationResponse {
    elicitation_id: String,
    run_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_code: Option<String>,
    server_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_name: Option<String>,
    provider_id: String,
    account_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_name: Option<String>,
    message: String,
    mode: McpElicitationRequestMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    requested_schema: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    origin: Option<String>,
    expires_at: i64,
}

impl From<McpPendingElicitationView> for McpPendingElicitationResponse {
    fn from(view: McpPendingElicitationView) -> Self {
        Self {
            elicitation_id: view.elicitation_id,
            run_code: view.run_code,
            session_code: view.session_code,
            server_code: view.server_code,
            server_name: view.server_name,
            provider_id: view.provider_id,
            account_kind: view.account_kind,
            tool_name: view.tool_name,
            message: view.message,
            mode: view.mode,
            requested_schema: view.requested_schema,
            url: view.url,
            origin: view.origin,
            expires_at: view.expires_at,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct McpPendingElicitationListResponse {
    elicitations: Vec<McpPendingElicitationResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct McpElicitationRespondResponse {
    elicitation_id: String,
    action: McpElicitationUserAction,
    accepted: bool,
}

fn error_response(status: StatusCode, code: &'static str, message: String) -> Response {
    (status, Json(ApiResponse::protocol_error(code, message))).into_response()
}

fn authorize(
    state: &AppState,
    auth: &RequestAuthContext,
    session: &str,
    locale: SupportedLocale,
) -> Result<(), Response> {
    let chat = match state.chats.get_session(session) {
        Ok(chat) => chat,
        Err(error) => return Err(super::error_mapper::chat_error_response(error)),
    };
    if chat.user_code.as_deref() != Some(auth.user().user_code.as_str()) {
        return Err(error_response(
            StatusCode::NOT_FOUND,
            "MCP_ELICITATION_NOT_FOUND",
            t!("tron.chat.elicitation_not_found", locale = locale).into_owned(),
        ));
    }
    Ok(())
}

pub async fn list(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(session_code): Path<String>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    if let Err(response) = authorize(&state, &auth, &session_code, locale) {
        return response;
    }
    let elicitations = state
        .mcp
        .elicitation_hub()
        .pending_for_session(&session_code)
        .into_iter()
        .map(McpPendingElicitationResponse::from)
        .collect();
    Json(ApiResponse::success(McpPendingElicitationListResponse {
        elicitations,
    }))
    .into_response()
}

pub async fn respond(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path((session_code, elicitation_id)): Path<(String, String)>,
    Json(request): Json<McpElicitationRespondRequest>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    if let Err(response) = authorize(&state, &auth, &session_code, locale) {
        return response;
    }
    let hub = state.mcp.elicitation_hub();
    let pending = hub.pending_for_session(&session_code);
    let Some(entry) = pending
        .iter()
        .find(|entry| entry.elicitation_id == elicitation_id)
        .cloned()
    else {
        return match hub.respond(
            &session_code,
            &elicitation_id,
            McpElicitationDecision::Cancel,
        ) {
            Err(McpElicitationRespondError::SessionMismatch) => error_response(
                StatusCode::FORBIDDEN,
                "MCP_ELICITATION_FORBIDDEN",
                t!("tron.chat.elicitation_forbidden", locale = locale).into_owned(),
            ),
            Err(McpElicitationRespondError::Expired) => error_response(
                StatusCode::GONE,
                "MCP_ELICITATION_EXPIRED",
                t!("tron.chat.elicitation_expired", locale = locale).into_owned(),
            ),
            _ => error_response(
                StatusCode::NOT_FOUND,
                "MCP_ELICITATION_NOT_FOUND",
                t!("tron.chat.elicitation_not_found", locale = locale).into_owned(),
            ),
        };
    };
    let decision = match request.action {
        McpElicitationUserAction::Cancel => McpElicitationDecision::Cancel,
        McpElicitationUserAction::Decline => McpElicitationDecision::Decline,
        McpElicitationUserAction::Accept => {
            if let Err(detail) = validate_elicitation_content(
                entry.requested_schema.as_ref(),
                entry.mode,
                request.content.as_ref(),
            ) {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "MCP_ELICITATION_INVALID_CONTENT",
                    t!(
                        "tron.chat.elicitation_invalid_content",
                        locale = locale,
                        detail = detail
                    ),
                );
            }
            McpElicitationDecision::Accept(request.content.unwrap_or(Value::Null))
        }
    };
    match hub.respond(&session_code, &elicitation_id, decision) {
        Ok(_) => Json(ApiResponse::success(McpElicitationRespondResponse {
            elicitation_id,
            action: request.action,
            accepted: matches!(request.action, McpElicitationUserAction::Accept),
        }))
        .into_response(),
        Err(McpElicitationRespondError::Expired) => error_response(
            StatusCode::GONE,
            "MCP_ELICITATION_EXPIRED",
            t!("tron.chat.elicitation_expired", locale = locale).into_owned(),
        ),
        Err(McpElicitationRespondError::SessionMismatch) => error_response(
            StatusCode::FORBIDDEN,
            "MCP_ELICITATION_FORBIDDEN",
            t!("tron.chat.elicitation_forbidden", locale = locale).into_owned(),
        ),
        Err(McpElicitationRespondError::NotFound) => error_response(
            StatusCode::NOT_FOUND,
            "MCP_ELICITATION_NOT_FOUND",
            t!("tron.chat.elicitation_not_found", locale = locale).into_owned(),
        ),
    }
}
