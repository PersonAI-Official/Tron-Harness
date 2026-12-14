use axum::response::sse::Event;
use serde_json::{Value, json};
use tron_i18n::t;

use crate::{
    app::AppState,
    application::{
        agent::{AgentInvocationError, ResolvedAgentRuntime},
        chat::{ChatSendError, ChatSendResult, SendChatMessageCommand, model_resolution::{self, PreparedChatModel}},
    },
    domain::chat::{ChatError, ChatSession},
    shared::locale::SupportedLocale,
};

#[derive(Debug)]
pub(crate) struct ChatSsePayload {
    pub(crate) event_name: String,
    pub(crate) data: Value,
    /// Request locale, kept so the serialization fallback can be localized even
    /// after the middleware scope has handed the body stream to the server.
    pub(crate) locale: SupportedLocale,
}

impl ChatSsePayload {
    pub(crate) fn agui(
        event_name: impl Into<String>,
        mut data: Value,
        locale: SupportedLocale,
    ) -> Self {
        let event_name = event_name.into();
        if event_name == "RUN_ERROR" {
            // Framework details can be raw transport diagnostics; localize them
            // at the request boundary and keep the original detail in server logs.
            let code = data.get("code").and_then(Value::as_str).unwrap_or_default();
            let detail = data
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default();
            data["message"] = json!(super::super::error_messages::message(
                code, detail, locale
            ));
        }
        Self {
            event_name,
            data,
            locale,
        }
    }

    pub(crate) fn event(&self) -> Event {
        Event::default()
            .event(self.event_name.clone())
            .json_data(&self.data)
            .unwrap_or_else(|_| {
                Event::default()
                    .event("RUN_ERROR")
                    .data(json!({"type":"RUN_ERROR","code":"CHAT_STREAM_SERIALIZATION_FAILED","message":t!("error.chat.stream_serialization_failed", locale = self.locale)}).to_string())
            })
    }
}

pub(crate) enum ChatStreamCompletion {
    Success(ChatSendResult),
    Error { code: String, message: String },
}

impl ChatStreamCompletion {
    pub(crate) fn payload(
        &self,
        session_code: &str,
        run_code: &str,
        locale: SupportedLocale,
    ) -> ChatSsePayload {
        match self {
            Self::Success(result) => {
                if matches!(result.run.status, "STEP_LIMIT" | "TOOL_CALL_LIMIT") {
                    return ChatSsePayload::agui(
                        "RUN_ERROR",
                        json!({
                            "type": "RUN_ERROR", "threadId": session_code, "runId": result.run.run_code,
                            "code": result.run.status, "message": super::super::error_messages::message(result.run.status, "", locale),
                            "result": result, "timestamp": chrono::Utc::now().timestamp_millis(),
                        }),
                        locale,
                    );
                }
                let outcome = result
                    .user_input_request
                    .as_ref()
                    .map(|request| {
                        json!({
                            "type": "interrupt",
                            "interrupts": [{
                                "id": request.request_code,
                                "reason": "input_required",
                                "message": request.intro,
                                "metadata": {
                                    "requestCode": request.request_code,
                                    "runCode": request.run_code,
                                    "questions": request.questions,
                                },
                            }],
                        })
                    })
                    .or_else(|| native_interrupt_outcome(result.run.native.as_ref()))
                    .unwrap_or_else(|| json!({ "type": "success" }));
                ChatSsePayload::agui(
                    "RUN_FINISHED",
                    json!({
                        "type": "RUN_FINISHED",
                        "threadId": session_code,
                        "runId": result.run.run_code,
                        "outcome": outcome,
                        "result": result,
                        "timestamp": chrono::Utc::now().timestamp_millis(),
                    }),
                    locale,
                )
            }
            Self::Error { code, message } => ChatSsePayload::agui(
                "RUN_ERROR",
                json!({
                    "type": "RUN_ERROR",
                    "threadId": session_code,
                    "runId": run_code,
                    "code": code,
                    "message": message,
                    "timestamp": chrono::Utc::now().timestamp_millis(),
                }),
                locale,
            ),
        }
    }
}

pub(crate) fn chat_send_error_code(error: &ChatSendError) -> &'static str {
    match error {
        ChatSendError::Chat(ChatError::AttachmentInvalid(_)) => "CHAT_ATTACHMENT_INVALID",
        ChatSendError::Chat(ChatError::AttachmentNotFound) => "CHAT_ATTACHMENT_NOT_FOUND",
        ChatSendError::Chat(ChatError::ArtifactNotFound) => "CHAT_ARTIFACT_NOT_FOUND",
        ChatSendError::Chat(ChatError::ArtifactChanged) => "CHAT_ARTIFACT_CHANGED",
        ChatSendError::Chat(ChatError::ArtifactUnavailable) => "CHAT_ARTIFACT_UNAVAILABLE",
        ChatSendError::Chat(
            error @ (ChatError::AnnotationsInvalid
            | ChatError::RequestedSkillsInvalid
            | ChatError::RequestedSkillForbidden
            | ChatError::GoalCommandInvalid
            | ChatError::GoalCommandUnavailable
            | ChatError::GoalCommandConflict),
        ) => {
            crate::application::chat::composer_input::descriptor(error)
                .unwrap()
                .code
        }
        ChatSendError::Chat(ChatError::MessageRequired) => "CHAT_MESSAGE_REQUIRED",
        ChatSendError::Chat(ChatError::MessageNotFound) => "CHAT_MESSAGE_NOT_FOUND",
        ChatSendError::Chat(ChatError::SessionNotFound) => "CHAT_SESSION_NOT_FOUND",
        ChatSendError::Chat(ChatError::SessionMustBeArchived) => "CHAT_SESSION_MUST_BE_ARCHIVED",
        ChatSendError::Chat(ChatError::SessionArchived) => "CHAT_SESSION_ARCHIVED",
        ChatSendError::Chat(ChatError::SessionRunActive) => "CHAT_SESSION_RUN_ACTIVE",
        ChatSendError::Chat(ChatError::ContainerDeleteRejected) => "CHAT_CONTAINER_DELETE_REJECTED",
        ChatSendError::Chat(ChatError::SessionLocationChanged) => "CHAT_SESSION_LOCATION_CHANGED",
        ChatSendError::Chat(ChatError::SessionTitleRequired) => "CHAT_SESSION_TITLE_REQUIRED",
        ChatSendError::Chat(ChatError::SessionOrderInvalid) => "CHAT_SESSION_ORDER_INVALID",
        ChatSendError::Chat(ChatError::WorkspaceRequired) => "CHAT_WORKSPACE_REQUIRED",
        ChatSendError::Chat(ChatError::WorkspaceForbidden) => "CHAT_WORKSPACE_FORBIDDEN",
        ChatSendError::Chat(ChatError::ProjectRequired) => "CHAT_PROJECT_REQUIRED",
        ChatSendError::Chat(ChatError::ProjectNameConflict) => {
            crate::application::chat::ArchiveError::TopicNameConflict
                .descriptor()
                .code
        }
        ChatSendError::Chat(ChatError::ProjectInvalid) => "CHAT_PROJECT_INVALID",
        ChatSendError::Chat(ChatError::DirectoryFixed) => "CHAT_DIRECTORY_FIXED",
        ChatSendError::Chat(ChatError::DirectoryInvalid) => "CHAT_DIRECTORY_INVALID",
        ChatSendError::Chat(ChatError::UserInputAlreadyAnswered) => {
            "CHAT_USER_INPUT_ALREADY_ANSWERED"
        }
        ChatSendError::Chat(ChatError::UserInputAnswerInvalid(_)) => {
            "CHAT_USER_INPUT_ANSWER_INVALID"
        }
        ChatSendError::Chat(ChatError::UserInputPending) => "CHAT_USER_INPUT_PENDING",
        ChatSendError::Chat(ChatError::UserInputRequestNotFound) => {
            "CHAT_USER_INPUT_REQUEST_NOT_FOUND"
        }
        ChatSendError::Chat(ChatError::StorageFailure) => "CHAT_STORAGE_FAILED",
        ChatSendError::Agent(error) => error.code(),
        ChatSendError::RunAlreadyActive { .. } => "CHAT_RUN_ALREADY_ACTIVE",
    }
}

pub(crate) fn chat_send_error_message(error: &ChatSendError, locale: SupportedLocale) -> String {
    if let ChatSendError::Chat(chat_error) = error {
        if crate::application::chat::composer_input::descriptor(chat_error).is_some() {
            return super::super::error_mapper::composer_error_message_for(chat_error, locale);
        }
    }
    let code = chat_send_error_code(error);
    let detail = match error {
        ChatSendError::Agent(error) => error.message(),
        ChatSendError::Chat(error) => format!("{error:?}"),
        ChatSendError::RunAlreadyActive { .. } => String::new(),
    };
    super::super::error_messages::message(code, &detail, locale)
}

pub(crate) fn normalized_required(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn normalized_optional(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(super) fn effective_agent_code(
    session: &ChatSession,
    request: &SendChatMessageCommand,
) -> String {
    let selected = if session.source_code.as_deref().is_some_and(|source| {
        source.starts_with("__assistant:") || source.starts_with("__knowledge:")
    }) {
        session.agent_code.clone()
    } else {
        normalized_optional(request.agent_code.clone()).or(session.agent_code.clone())
    };
    selected.unwrap_or_else(|| "main-agent".to_string())
}

pub(crate) fn resolve_chat_agent_runtime(
    state: &AppState,
    session: &ChatSession,
    request: &SendChatMessageCommand,
) -> Result<ResolvedAgentRuntime, ChatSendError> {
    let effective_agent_code = effective_agent_code(session, request);
    let runtime = if session.source_code.as_deref().is_some_and(|source| {
        source.starts_with("__assistant:") || source.starts_with("__knowledge:")
    }) {
        state
            .agent_management
            .resolve_platform_agent_runtime(Some(effective_agent_code.as_str()))
    } else {
        state.agent_management.resolve_workspace_agent_runtime(
            &session.workspace_code,
            Some(effective_agent_code.as_str()),
        )
    };
    runtime.map_err(|error| match error {
        crate::domain::agent::AgentManagementError::InvalidWorkspace => {
            ChatSendError::Chat(ChatError::WorkspaceForbidden)
        }
        crate::domain::agent::AgentManagementError::SystemAgentNotFound => {
            ChatSendError::Agent(AgentInvocationError::RuntimeFailed(format!(
                "agent `{effective_agent_code}` was not found"
            )))
        }
        crate::domain::agent::AgentManagementError::SystemAgentUnavailable => {
            ChatSendError::Agent(AgentInvocationError::RuntimeFailed(format!(
                "agent `{effective_agent_code}` is unavailable or disabled for this workspace"
            )))
        }
        crate::domain::agent::AgentManagementError::InternalAgentNotFound
        | crate::domain::agent::AgentManagementError::InternalAgentCodeInvalid
        | crate::domain::agent::AgentManagementError::InternalAgentCodeConflict
        | crate::domain::agent::AgentManagementError::BuiltinAgentReadOnly
        | crate::domain::agent::AgentManagementError::PlatformAgentReadOnly
        | crate::domain::agent::AgentManagementError::InternalAgentGroupInvalid
        | crate::domain::agent::AgentManagementError::InternalAgentDefinitionInvalid
        | crate::domain::agent::AgentManagementError::InternalAgentPolicyInvalid
        | crate::domain::agent::AgentManagementError::ToolPermissionInvalid
        | crate::domain::agent::AgentManagementError::InternalMcpServerAssignmentStale(_)
        | crate::domain::agent::AgentManagementError::InternalToolAssignmentStale(_)
        | crate::domain::agent::AgentManagementError::InternalToolUnknown(_) => {
            ChatSendError::Agent(AgentInvocationError::RuntimeFailed(format!(
                "agent `{effective_agent_code}` is not available for this workspace"
            )))
        }
        crate::domain::agent::AgentManagementError::StorageFailure => ChatSendError::Agent(
            AgentInvocationError::RuntimeFailed("agent runtime resolution failed".into()),
        ),
    })
}

pub(crate) fn prepare_send_model(
    state: &AppState,
    session: &ChatSession,
    request: &SendChatMessageCommand,
    runtime: &ResolvedAgentRuntime,
) -> Result<PreparedChatModel, ChatSendError> {
    model_resolution::prepare_send_model(
        &state.models,
        &state.model_providers,
        &state.agent_management,
        session,
        request,
        runtime,
    )
}

// This decorates the independently completed product response when replay failed;
// normal streaming preserves the SDK's native terminal verbatim.
fn native_interrupt_outcome(
    native: Option<&crate::domain::agent::AgentNativeRunOutcome>,
) -> Option<Value> {
    use crate::domain::agent::{AgentNativeInteractionKind, AgentNativeRunStatus};
    let native = native.filter(|native| native.status == AgentNativeRunStatus::AwaitingInput)?;
    let interrupts=native.interactions.iter().map(|interaction| {
        let message=serde_json::from_value::<eliteforge_agent_core::Content>(interaction.prompt.clone()).ok().map(|content|content.text());
        let (reason,tool_call_id)=match &interaction.kind {
            AgentNativeInteractionKind::Input=>("input_required",None),
            AgentNativeInteractionKind::Approval{invocation_id}=>("tool_call",Some(invocation_id)),
        };
        let mut value=json!({"id":interaction.id,"reason":reason,"responseSchema":interaction.response_schema,"metadata":{"nativeInteraction":interaction}});
        if let Some(message)=message {value["message"]=json!(message);}
        if let Some(id)=tool_call_id {value["toolCallId"]=json!(id);}
        value
    }).collect::<Vec<_>>();
    Some(json!({"type":"interrupt","interrupts":interrupts}))
}

#[cfg(test)]
mod tests {
    use super::effective_agent_code;
    use crate::{
        application::chat::SendChatMessageCommand,
        domain::{
            agent::ToolExecutionMode,
            chat::{ChatSession, ChatSessionSourceType, ChatSessionStatus},
        },
    };
    use serde_json::json;

    fn sample_session(
        source_code: Option<&str>,
        agent_code: Option<&str>,
        last_run_code: Option<&str>,
    ) -> ChatSession {
        ChatSession {
            execution_mode: ToolExecutionMode::Controlled,
            plan_mode: false,
            id: 1,
            session_code: "sess-1".into(),
            workspace_code: "ws-1".into(),
            project_code: None,
            directory_code: None,
            working_directory_code: None,
            user_code: Some("user-1".into()),
            task_code: None,
            source_type: ChatSessionSourceType::Manual,
            source_code: source_code.map(str::to_owned),
            agent_code: agent_code.map(str::to_owned),
            system_agent_session_id: Some("legacy-ext-id".into()),
            title: "Test".into(),
            status: ChatSessionStatus::Active,
            sort_order: None,
            last_run_code: last_run_code.map(str::to_owned),
            last_run_status: Some("COMPLETED".into()),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
        }
    }

    fn command_with_agent(agent_code: Option<&str>) -> SendChatMessageCommand {
        serde_json::from_value(json!({ "agentCode": agent_code })).expect("valid command")
    }

    #[test]
    fn regular_session_with_prior_run_allows_switching_main_to_external_and_between_externals() {
        let main_started = sample_session(None, Some("main-agent"), Some("run-1"));
        assert_eq!(
            effective_agent_code(&main_started, &command_with_agent(Some("codex"))),
            "codex"
        );

        let codex_started = sample_session(None, Some("codex"), Some("run-2"));
        assert_eq!(
            effective_agent_code(&codex_started, &command_with_agent(Some("opencode"))),
            "opencode"
        );
        assert_eq!(
            effective_agent_code(&codex_started, &command_with_agent(None)),
            "codex"
        );
    }

    #[test]
    fn platform_special_sessions_remain_pinned() {
        let assistant = sample_session(Some("__assistant:person-1"), Some("person-agent"), Some("run-1"));
        assert_eq!(
            effective_agent_code(&assistant, &command_with_agent(Some("codex"))),
            "person-agent"
        );

        let knowledge = sample_session(Some("__knowledge:kb-1"), Some("knowledge-agent"), Some("run-1"));
        assert_eq!(
            effective_agent_code(&knowledge, &command_with_agent(Some("codex"))),
            "knowledge-agent"
        );
    }
}
