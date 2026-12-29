use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

use super::{super::auth::RequestAuthContext, error_mapper::chat_error_response};
use crate::{
    app::AppState,
    application::short_term_memory::GoalSessionCommand,
    domain::{chat::ChatError, short_term_memory::GoalExecutionState},
    response::ApiResponse,
    shared::locale::SupportedLocale,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ResumeGoalRequest {
    session_code: String,
    goal_code: Option<String>,
    expected_revision: Option<u64>,
    agent_code: Option<String>,
    model_selection: Option<crate::domain::model_provider::ModelSelection>,
    model_code: Option<String>,
    system_model_id: Option<String>,
    reasoning_effort: Option<crate::domain::reasoning::ReasoningEffort>,
}

#[derive(Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
enum ResumeDisposition {
    Accepted,
    Running,
    WaitingInput,
    WaitingApproval,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResumeGoalResponse {
    disposition: ResumeDisposition,
    run_code: Option<String>,
}

pub async fn resume_goal(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    request: Result<Json<ResumeGoalRequest>, JsonRejection>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    let request = match super::short_term_memory::parse_json_command(request, locale) {
        Ok(request) => request,
        Err(response) => return *response,
    };
    if let Err(error) = state.chats.ensure_session_writable(&request.session_code) {
        return chat_error_response(error);
    }
    let view = match state
        .short_term_memory
        .get_active_goal(&request.session_code)
    {
        Ok(Some(view))
            if request
                .goal_code
                .as_ref()
                .is_none_or(|id| *id == view.goal.goal_code) =>
        {
            view
        }
        Ok(_) => return chat_error_response(ChatError::GoalCommandConflict),
        Err(error) => {
            return super::short_term_memory::short_term_memory_error_response(error, locale);
        }
    };
    let revision = request
        .expected_revision
        .unwrap_or(view.goal.revision as u64);
    let active_run = match state.active_runs.snapshot(&request.session_code) {
        Ok(run) => run,
        Err(_) => return chat_error_response(ChatError::StorageFailure),
    };
    let execution = view.goal.execution_state;
    if active_run.is_some() || execution != GoalExecutionState::Idle {
        let _view = if view.goal.status == "ACTIVE" {
            view
        } else {
            match state.short_term_memory.resume_goal_at_revision(
                GoalSessionCommand {
                    session_code: request.session_code.clone(),
                    goal_code: Some(view.goal.goal_code.clone()),
                },
                revision,
            ) {
                Ok(view) => view,
                Err(error) => {
                    return super::short_term_memory::short_term_memory_error_response(
                        error, locale,
                    );
                }
            }
        };
        let disposition = match execution {
            GoalExecutionState::WaitingInput => ResumeDisposition::WaitingInput,
            GoalExecutionState::WaitingApproval => ResumeDisposition::WaitingApproval,
            _ => ResumeDisposition::Running,
        };
        if let Err(error) = state.chats.update_session(
            &request.session_code,
            crate::application::chat::UpdateChatSessionCommand {
                title: None,
                execution_mode: Some(crate::domain::agent::ToolExecutionMode::AutoApprove),
                plan_mode: Some(false),
            },
        ) {
            return chat_error_response(error);
        }
        return Json(ApiResponse::success(ResumeGoalResponse {
            disposition,
            run_code: active_run.map(|run| run.run_code),
        }))
        .into_response();
    }
    let mut command = match state.chats.native_resume_command(
        &request.session_code,
        vec![],
        request.model_code,
        request.reasoning_effort,
    ) {
        Ok(command) => command,
        Err(error) => return chat_error_response(error),
    };
    command.agent_code = request.agent_code.or(command.agent_code);
    command.model_selection = request.model_selection.or(command.model_selection);
    command.system_model_id = request.system_model_id;
    command.content = Some(
        tron_i18n::t!(
            "tron.chat.goal_resume_prompt",
            locale = auth.locale.as_str()
        )
        .into_owned(),
    );
    let goal_resume = (view.goal.goal_code, revision);
    match super::handler::start_goal_chat_run(
        &state,
        auth,
        request.session_code,
        command,
        goal_resume,
    )
    .await
    {
        Ok(run_code) => Json(ApiResponse::success(ResumeGoalResponse {
            disposition: ResumeDisposition::Accepted,
            run_code: Some(run_code),
        }))
        .into_response(),
        Err(response) => response,
    }
}
