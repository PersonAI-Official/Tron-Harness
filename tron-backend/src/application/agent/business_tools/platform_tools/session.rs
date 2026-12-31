use std::sync::Arc;

use serde::Deserialize;

use crate::{
    application::chat::{ChatService, CreateChatSessionCommand, UpdateChatSessionCommand},
    domain::{
        agent::{AgentRunContext, Tool, ToolError, ToolExecutionResult, ToolRequest},
        chat::{ChatSession, ChatSessionSourceType, ChatSessionStatus},
    },
};

use super::common::{
    ensure_workspace_match, enum_tool_error, json_observation, normalize_optional_token,
    optional_trimmed, page_records, parse_tool_input, resolve_optional_workspace_code,
    service_tool_error,
};

pub(super) fn tools(chats: ChatService) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(SessionPageTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionGetTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionMessagesTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionCreateTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionUpdateTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionMoveTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionArchiveTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionRestoreTool {
            chats: chats.clone(),
        }),
        Arc::new(SessionDeleteTool { chats }),
    ]
}

fn load_workspace_session(
    chats: &ChatService,
    workspace_code: &str,
    session_code: &str,
) -> Result<ChatSession, ToolError> {
    let session_code = session_code.trim();
    if session_code.is_empty() {
        return Err(ToolError::ExecutionFailed(
            "sessionCode is required.".to_string(),
        ));
    }
    let session = chats
        .get_session(session_code)
        .map_err(service_tool_error)?;
    ensure_workspace_match(workspace_code, &session.workspace_code, "session")?;
    Ok(session)
}

fn parse_source_type(value: Option<&str>) -> Result<Option<ChatSessionSourceType>, ToolError> {
    let Some(token) = normalize_optional_token(value) else {
        return Ok(None);
    };
    match token.as_str() {
        "manual" | "chat" => Ok(Some(ChatSessionSourceType::Manual)),
        "task" => Ok(Some(ChatSessionSourceType::Task)),
        "automation" => Ok(Some(ChatSessionSourceType::Automation)),
        other => Err(enum_tool_error("sourceType", other)),
    }
}

fn parse_status(value: Option<&str>) -> Result<Option<ChatSessionStatus>, ToolError> {
    let Some(token) = normalize_optional_token(value) else {
        return Ok(None);
    };
    match token.as_str() {
        "active" => Ok(Some(ChatSessionStatus::Active)),
        "archived" => Ok(Some(ChatSessionStatus::Archived)),
        other => Err(enum_tool_error("status", other)),
    }
}

#[derive(Clone)]
struct SessionPageTool {
    chats: ChatService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionPageInput {
    workspace_code: Option<String>,
    current: Option<usize>,
    size: Option<usize>,
    search: Option<String>,
    project_code: Option<String>,
    directory_code: Option<String>,
    source_type: Option<String>,
    status: Option<String>,
    include_archived: Option<bool>,
}

impl Tool for SessionPageTool {
    fn name(&self) -> &str {
        "session_page"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionPageInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let source_type = parse_source_type(input.source_type.as_deref())?;
        let status = parse_status(input.status.as_deref())?;
        let include_archived =
            input.include_archived.unwrap_or(false) || status == Some(ChatSessionStatus::Archived);
        let project_filter = optional_trimmed(input.project_code);
        let directory_filter = optional_trimmed(input.directory_code);
        let search = optional_trimmed(input.search).map(|value| value.to_ascii_lowercase());

        let mut records = self
            .chats
            .list_sessions_in_workspace(&workspace_code, source_type)
            .map_err(service_tool_error)?;

        records.retain(|session| {
            if !include_archived && session.status != ChatSessionStatus::Active {
                return false;
            }
            if let Some(target_status) = status
                && session.status != target_status {
                    return false;
                }
            if let Some(project) = project_filter.as_deref()
                && session.project_code.as_deref() != Some(project) {
                    return false;
                }
            if let Some(directory) = directory_filter.as_deref()
                && session.directory_code.as_deref() != Some(directory)
                    && session.working_directory_code.as_deref() != Some(directory)
                {
                    return false;
                }
            if let Some(query) = search.as_deref() {
                let haystack = format!(
                    "{} {} {} {} {} {}",
                    session.session_code,
                    session.title,
                    session.project_code.as_deref().unwrap_or(""),
                    session.directory_code.as_deref().unwrap_or(""),
                    session.task_code.as_deref().unwrap_or(""),
                    session.source_code.as_deref().unwrap_or(""),
                )
                .to_ascii_lowercase();
                if !haystack.contains(query) {
                    return false;
                }
            }
            true
        });

        let output = page_records(records, input.current, input.size);
        json_observation(self.name(), &output)
    }
}

#[derive(Clone)]
struct SessionGetTool {
    chats: ChatService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionCodeInput {
    workspace_code: Option<String>,
    session_code: String,
}

impl Tool for SessionGetTool {
    fn name(&self) -> &str {
        "session_get"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionCodeInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let session = load_workspace_session(&self.chats, &workspace_code, &input.session_code)?;
        json_observation(self.name(), &session)
    }
}

#[derive(Clone)]
struct SessionMessagesTool {
    chats: ChatService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionMessagesInput {
    workspace_code: Option<String>,
    session_code: String,
    current: Option<usize>,
    size: Option<usize>,
}

impl Tool for SessionMessagesTool {
    fn name(&self) -> &str {
        "session_messages"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionMessagesInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let session = load_workspace_session(&self.chats, &workspace_code, &input.session_code)?;
        let messages = self
            .chats
            .list_messages(&session.session_code)
            .map_err(service_tool_error)?;
        let output = page_records(messages, input.current, input.size);
        json_observation(self.name(), &output)
    }
}

#[derive(Clone)]
struct SessionCreateTool {
    chats: ChatService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionCreateInput {
    workspace_code: Option<String>,
    title: Option<String>,
    project_code: Option<String>,
    directory_code: Option<String>,
    working_directory_code: Option<String>,
    task_code: Option<String>,
    agent_code: Option<String>,
    source_type: Option<String>,
}

impl Tool for SessionCreateTool {
    fn name(&self) -> &str {
        "session_create"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionCreateInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let source_type = parse_source_type(input.source_type.as_deref())?;
        let created = self
            .chats
            .create_session(
                CreateChatSessionCommand {
                    workspace_code: Some(workspace_code),
                    project_code: optional_trimmed(input.project_code),
                    directory_code: optional_trimmed(input.directory_code),
                    working_directory_code: optional_trimmed(input.working_directory_code),
                    task_code: optional_trimmed(input.task_code),
                    source_type,
                    source_code: None,
                    agent_code: optional_trimmed(input.agent_code),
                    title: optional_trimmed(input.title),
                    execution_mode: Default::default(),
                    plan_mode: false,
                    page_context: None,
                },
                context.user_code.clone(),
            )
            .map_err(service_tool_error)?;
        json_observation(self.name(), &created)
    }
}

#[derive(Clone)]
struct SessionUpdateTool {
    chats: ChatService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionUpdateInput {
    workspace_code: Option<String>,
    session_code: String,
    title: Option<String>,
}

impl Tool for SessionUpdateTool {
    fn name(&self) -> &str {
        "session_update"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionUpdateInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let session = load_workspace_session(&self.chats, &workspace_code, &input.session_code)?;
        let updated = self
            .chats
            .update_session(
                &session.session_code,
                UpdateChatSessionCommand {
                    title: optional_trimmed(input.title),
                    execution_mode: None,
                    plan_mode: None,
                },
            )
            .map_err(service_tool_error)?;
        json_observation(self.name(), &updated)
    }
}

#[derive(Clone)]
struct SessionMoveTool {
    chats: ChatService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionMoveInput {
    workspace_code: Option<String>,
    session_code: String,
    project_code: Option<String>,
    directory_code: Option<String>,
    working_directory_code: Option<String>,
}

impl Tool for SessionMoveTool {
    fn name(&self) -> &str {
        "session_move"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionMoveInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let session = load_workspace_session(&self.chats, &workspace_code, &input.session_code)?;
        let project_code = optional_trimmed(input.project_code);
        let directory_code = optional_trimmed(input.directory_code);
        let working_directory_code = optional_trimmed(input.working_directory_code);

        let moved = if project_code.is_some() || directory_code.is_some() {
            self.chats
                .move_session(&session.session_code, project_code, directory_code)
                .map_err(service_tool_error)?
        } else {
            self.chats
                .change_session_directory(&session.session_code, working_directory_code)
                .map_err(service_tool_error)?
        };
        json_observation(self.name(), &moved)
    }
}

#[derive(Clone)]
struct SessionArchiveTool {
    chats: ChatService,
}

impl Tool for SessionArchiveTool {
    fn name(&self) -> &str {
        "session_archive"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionCodeInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let session = load_workspace_session(&self.chats, &workspace_code, &input.session_code)?;
        if context.conversation_code.as_deref() == Some(session.session_code.as_str()) {
            return Err(service_tool_error(
                crate::domain::chat::ChatError::SessionRunActive,
            ));
        }
        let archived = crate::adapters::outbound::persistence::sqlite::framework_storage::blocking(
            self.chats.stop_and_archive_session(&session.session_code),
        )
        .map_err(service_tool_error)?;
        json_observation(self.name(), &archived)
    }
}

#[derive(Clone)]
struct SessionRestoreTool {
    chats: ChatService,
}

impl Tool for SessionRestoreTool {
    fn name(&self) -> &str {
        "session_restore"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionCodeInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let session = load_workspace_session(&self.chats, &workspace_code, &input.session_code)?;
        let restored = self
            .chats
            .restore_session(&session.session_code)
            .map_err(service_tool_error)?;
        json_observation(self.name(), &restored)
    }
}

#[derive(Clone)]
struct SessionDeleteTool {
    chats: ChatService,
}

impl Tool for SessionDeleteTool {
    fn name(&self) -> &str {
        "session_delete"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: SessionCodeInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let session = load_workspace_session(&self.chats, &workspace_code, &input.session_code)?;
        if context.conversation_code.as_deref() == Some(session.session_code.as_str()) {
            return Err(service_tool_error(
                crate::domain::chat::ChatError::SessionRunActive,
            ));
        }
        let deleted = crate::adapters::outbound::persistence::sqlite::framework_storage::blocking(
            self.chats.stop_and_delete_session(&session.session_code),
        )
        .map_err(service_tool_error)?;
        json_observation(self.name(), &deleted)
    }
}
