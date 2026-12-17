//! Lightweight token usage of one session's committed steps, so clients can
//! render totals and cache-hit rates without paging the whole history.
use crate::{adapters::inbound::http::auth::RequestAuthContext, app::AppState, response::ApiResponse, shared::locale::SupportedLocale};
use axum::{Json, extract::{Path, State}, response::{IntoResponse, Response}};
use eliteforge_agent_core as fw;
use serde::Serialize;
use utoipa::ToSchema;

pub(crate) fn summary_schema(value: &fw::UsageSummary) -> UsageSummaryResponse {
    UsageSummaryResponse {
        input_tokens: value.input_tokens,
        output_tokens: value.output_tokens,
        cached_input_tokens: value.cached_input_tokens,
        reasoning_tokens: value.reasoning_tokens,
        steps: value.steps,
        latest: value.latest.as_ref().map(|latest| StepUsageResponse {
            step_id: latest.step_id.clone(),
            run_id: latest.run_id.to_string(),
            model: latest.model.as_ref().map(|model| model.model.clone()),
            input_tokens: latest.input_tokens,
            output_tokens: latest.output_tokens,
            cached_input_tokens: latest.cached_input_tokens,
            reasoning_tokens: latest.reasoning_tokens,
            finished_at_ms: latest.finished_at_ms,
        }),
    }
}

/// Aggregated usage of every committed model step of a session.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummaryResponse {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub reasoning_tokens: u64,
    /// Finished model steps that reported usage.
    pub steps: u32,
    /// The most recent finished model step; absent when no step reported usage.
    pub latest: Option<StepUsageResponse>,
}

/// Usage and model of the most recent finished model step.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StepUsageResponse {
    pub step_id: String,
    pub run_id: String,
    pub model: Option<String>,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub finished_at_ms: Option<u64>,
}

#[utoipa::path(get, path="/api/v1/chats/sessions/{session_code}/usage-summary", tag="Chats",
    params(("session_code"=String,Path),("workspace_code"=Option<String>,Query)),
    responses((status=200,body=ApiResponse<Option<UsageSummaryResponse>>)))]
pub async fn usage_summary(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(session): Path<String>,
) -> Response {
    let result = async {
        let framework = state
            .agent_framework
            .storage_framework()
            .await
            .map_err(|_| fw::StateError::Backend("framework unavailable".into()))?;
        framework
            .history()
            .map_err(|_| fw::StateError::Backend("history unavailable".into()))?
            .usage_summaries(&[session])
            .await
    }
    .await;
    match result {
        Ok(mut summaries) => {
            let summary = summaries.pop().flatten().as_ref().map(summary_schema);
            Json(ApiResponse::success(summary)).into_response()
        }
        Err(error) => super::history::history_error(error, SupportedLocale::from_raw(&auth.locale)),
    }
}
