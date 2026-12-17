//! Session plan and artifact HTTP endpoints.
//!
//! Every endpoint owns an independent request/response DTO and always wraps its
//! payload in `ApiResponse<T>`.

use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use crate::{
    adapters::inbound::http::auth::RequestAuthContext,
    app::AppState,
    domain::{
        agent::ToolExecutionMode,
        chat::{
            ArtifactAction, ChatError, ChatSession, ChatSessionSourceType, ChatSessionStatus,
            SessionArtifactEntry, SessionPlanDocument, SessionPlanMetadata, SessionPlanStatus,
        },
    },
    response::ApiResponse,
};

use super::error_mapper::chat_error_response;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveSessionPlanRequest {
    #[serde(default)]
    pub expected_revision: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GetSessionPlanResponse {
    pub plan: Option<SessionPlanDetailResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPlanDetailResponse {
    pub plan_id: String,
    pub session_code: String,
    pub title: String,
    pub summary: Option<String>,
    pub status: SessionPlanStatus,
    pub revision: i64,
    pub approved_revision: Option<i64>,
    pub approved_at: Option<String>,
    pub byte_size: u64,
    pub created_at: String,
    pub updated_at: String,
    pub content: String,
}

impl SessionPlanDetailResponse {
    fn from_document(document: SessionPlanDocument) -> Self {
        Self {
            plan_id: document.metadata.plan_id,
            session_code: document.metadata.session_code,
            title: document.metadata.title,
            summary: document.metadata.summary,
            status: document.metadata.status,
            revision: document.metadata.revision,
            approved_revision: document.metadata.approved_revision,
            approved_at: document.metadata.approved_at,
            byte_size: document.metadata.byte_size,
            created_at: document.metadata.created_at,
            updated_at: document.metadata.updated_at,
            content: document.content,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPlanSummaryResponse {
    pub plan_id: String,
    pub session_code: String,
    pub title: String,
    pub summary: Option<String>,
    pub status: SessionPlanStatus,
    pub revision: i64,
    pub approved_revision: Option<i64>,
    pub approved_at: Option<String>,
    pub byte_size: u64,
    pub created_at: String,
    pub updated_at: String,
}

impl SessionPlanSummaryResponse {
    fn from_metadata(metadata: SessionPlanMetadata) -> Self {
        Self {
            plan_id: metadata.plan_id,
            session_code: metadata.session_code,
            title: metadata.title,
            summary: metadata.summary,
            status: metadata.status,
            revision: metadata.revision,
            approved_revision: metadata.approved_revision,
            approved_at: metadata.approved_at,
            byte_size: metadata.byte_size,
            created_at: metadata.created_at,
            updated_at: metadata.updated_at,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSessionResponse {
    pub execution_mode: ToolExecutionMode,
    pub plan_mode: bool,
    pub id: i64,
    pub session_code: String,
    pub workspace_code: String,
    pub project_code: Option<String>,
    pub directory_code: Option<String>,
    pub working_directory_code: Option<String>,
    pub user_code: Option<String>,
    pub task_code: Option<String>,
    pub source_type: ChatSessionSourceType,
    pub source_code: Option<String>,
    pub agent_code: Option<String>,
    pub system_agent_session_id: Option<String>,
    pub title: String,
    pub status: ChatSessionStatus,
    pub sort_order: Option<i64>,
    pub last_run_code: Option<String>,
    pub last_run_status: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl From<ChatSession> for ChatSessionResponse {
    fn from(session: ChatSession) -> Self {
        Self {
            execution_mode: session.execution_mode,
            plan_mode: session.plan_mode,
            id: session.id,
            session_code: session.session_code,
            workspace_code: session.workspace_code,
            project_code: session.project_code,
            directory_code: session.directory_code,
            working_directory_code: session.working_directory_code,
            user_code: session.user_code,
            task_code: session.task_code,
            source_type: session.source_type,
            source_code: session.source_code,
            agent_code: session.agent_code,
            system_agent_session_id: session.system_agent_session_id,
            title: session.title,
            status: session.status,
            sort_order: session.sort_order,
            last_run_code: session.last_run_code,
            last_run_status: session.last_run_status,
            created_at: session.created_at,
            updated_at: session.updated_at,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApproveSessionPlanResponse {
    pub plan: SessionPlanSummaryResponse,
    pub session: ChatSessionResponse,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSessionArtifactsResponse {
    pub items: Vec<SessionArtifactItemResponse>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionArtifactItemResponse {
    pub run_code: String,
    pub id: String,
    pub display: String,
    pub description: Option<String>,
    pub media_type: Option<String>,
    pub byte_size: Option<u64>,
    pub actions: Vec<ArtifactAction>,
}

impl From<SessionArtifactEntry> for SessionArtifactItemResponse {
    fn from(entry: SessionArtifactEntry) -> Self {
        Self {
            run_code: entry.run_code,
            id: entry.item.id,
            display: entry.item.display,
            description: entry.item.description,
            media_type: entry.item.media_type,
            byte_size: entry.item.byte_size,
            actions: entry.item.actions,
        }
    }
}

pub async fn get_session_plan(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
) -> Response {
    match state.chats.get_session_plan(&session_code) {
        Ok(plan) => Json(ApiResponse::success(GetSessionPlanResponse {
            plan: plan.map(SessionPlanDetailResponse::from_document),
        }))
        .into_response(),
        Err(error) => chat_error_response(error),
    }
}

pub async fn approve_session_plan(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
    request: Result<Json<ApproveSessionPlanRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match request {
        Ok(request) => request,
        Err(_) => {
            return chat_error_response(ChatError::PlanInvalidInput(
                "request body is invalid".into(),
            ));
        }
    };
    match state
        .chats
        .approve_session_plan(&session_code, request.expected_revision)
    {
        Ok((plan, session)) => Json(ApiResponse::success(ApproveSessionPlanResponse {
            plan: SessionPlanSummaryResponse::from_metadata(plan),
            session: ChatSessionResponse::from(session),
        }))
        .into_response(),
        Err(error) => chat_error_response(error),
    }
}

pub async fn list_session_artifacts(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
) -> Response {
    match state.chats.list_session_artifacts(&session_code) {
        Ok(entries) => Json(ApiResponse::success(ListSessionArtifactsResponse {
            items: entries
                .into_iter()
                .map(SessionArtifactItemResponse::from)
                .collect(),
        }))
        .into_response(),
        Err(error) => chat_error_response(error),
    }
}
