//! PersonAI tools for inspecting, executing, and recovering authorized workspace tasks.

use super::work_changes;
use crate::domain::agent::{
    AgentRunContext, Tool, ToolError, ToolExecutionControl, ToolExecutionFuture,
    ToolExecutionResult, ToolObservation, ToolRegistry, ToolRequest,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceTaskAnswer {
    pub interaction_id: String,
    pub value: Value,
}

#[async_trait::async_trait]
pub trait WorkspaceTaskOps: Send + Sync {
    async fn inspect(
        &self,
        assistant_code: &str,
        task_code: &str,
        history_limit: usize,
    ) -> Result<Value, String>;

    async fn execute(
        &self,
        assistant_code: &str,
        user_code: &str,
        locale: &str,
        task_code: &str,
    ) -> Result<Value, String>;

    async fn resume(
        &self,
        assistant_code: &str,
        user_code: &str,
        locale: &str,
        task_code: &str,
        message: Option<String>,
        answers: Vec<WorkspaceTaskAnswer>,
    ) -> Result<Value, String>;
}

pub fn register_workspace_task_tools(
    registry: &ToolRegistry,
    ops: Arc<dyn WorkspaceTaskOps>,
) -> Result<(), ToolError> {
    registry.register(Arc::new(WorkspaceTaskInspectTool { ops: ops.clone() }))?;
    registry.register(Arc::new(WorkspaceTaskExecuteTool { ops: ops.clone() }))?;
    registry.register(Arc::new(WorkspaceTaskResumeTool { ops }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InspectInput {
    task_code: String,
    history_limit: Option<usize>,
}

struct WorkspaceTaskInspectTool {
    ops: Arc<dyn WorkspaceTaskOps>,
}

impl Tool for WorkspaceTaskInspectTool {
    fn name(&self) -> &str {
        "assistant_workspace_task_inspect"
    }

    fn exec(
        &self,
        _request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        Err(ToolError::ExecutionFailed(
            "assistant_workspace_task_inspect requires async execution".into(),
        ))
    }

    fn exec_async<'a>(
        &'a self,
        request: ToolRequest,
        context: &'a AgentRunContext,
        control: &'a dyn ToolExecutionControl,
    ) -> Option<ToolExecutionFuture<'a>> {
        Some(Box::pin(async move {
            control.check_active()?;
            let assistant = work_changes::owner(context)?.to_owned();
            let input: InspectInput = serde_json::from_value(request.input)
                .map_err(|e| ToolError::ExecutionFailed(format!("Invalid input: {e}")))?;
            if input.task_code.trim().is_empty() {
                return Err(ToolError::ExecutionFailed("taskCode is required".into()));
            }
            let limit = input.history_limit.unwrap_or(12).clamp(1, 50);
            let value = self
                .ops
                .inspect(&assistant, input.task_code.trim(), limit)
                .await
                .map_err(ToolError::ExecutionFailed)?;
            Ok(ToolExecutionResult::observation(ToolObservation {
                tool_name: self.name().into(),
                output: value.to_string(),
            }))
        }))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ExecuteInput {
    task_code: String,
}

struct WorkspaceTaskExecuteTool {
    ops: Arc<dyn WorkspaceTaskOps>,
}

impl Tool for WorkspaceTaskExecuteTool {
    fn name(&self) -> &str {
        "assistant_workspace_task_execute"
    }

    fn exec(
        &self,
        _request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        Err(ToolError::ExecutionFailed(
            "assistant_workspace_task_execute requires async execution".into(),
        ))
    }

    fn exec_async<'a>(
        &'a self,
        request: ToolRequest,
        context: &'a AgentRunContext,
        control: &'a dyn ToolExecutionControl,
    ) -> Option<ToolExecutionFuture<'a>> {
        Some(Box::pin(async move {
            control.check_active()?;
            let assistant = work_changes::owner(context)?.to_owned();
            let user_code = context
                .user_code
                .as_deref()
                .filter(|u| !u.trim().is_empty())
                .ok_or_else(|| {
                    ToolError::ExecutionFailed(
                        "Workspace task execution requires a bound user".into(),
                    )
                })?
                .to_owned();
            let locale = context.locale.clone();
            let input: ExecuteInput = serde_json::from_value(request.input)
                .map_err(|e| ToolError::ExecutionFailed(format!("Invalid input: {e}")))?;
            if input.task_code.trim().is_empty() {
                return Err(ToolError::ExecutionFailed("taskCode is required".into()));
            }
            let value = self
                .ops
                .execute(&assistant, &user_code, &locale, input.task_code.trim())
                .await
                .map_err(ToolError::ExecutionFailed)?;
            Ok(ToolExecutionResult::observation(ToolObservation {
                tool_name: self.name().into(),
                output: value.to_string(),
            }))
        }))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResumeInput {
    task_code: String,
    message: Option<String>,
    #[serde(default)]
    answers: Vec<WorkspaceTaskAnswer>,
}

struct WorkspaceTaskResumeTool {
    ops: Arc<dyn WorkspaceTaskOps>,
}

impl Tool for WorkspaceTaskResumeTool {
    fn name(&self) -> &str {
        "assistant_workspace_task_resume"
    }

    fn exec(
        &self,
        _request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        Err(ToolError::ExecutionFailed(
            "assistant_workspace_task_resume requires async execution".into(),
        ))
    }

    fn exec_async<'a>(
        &'a self,
        request: ToolRequest,
        context: &'a AgentRunContext,
        control: &'a dyn ToolExecutionControl,
    ) -> Option<ToolExecutionFuture<'a>> {
        Some(Box::pin(async move {
            control.check_active()?;
            let assistant = work_changes::owner(context)?.to_owned();
            let user_code = context
                .user_code
                .as_deref()
                .filter(|u| !u.trim().is_empty())
                .ok_or_else(|| {
                    ToolError::ExecutionFailed("Workspace task resume requires a bound user".into())
                })?
                .to_owned();
            let locale = context.locale.clone();
            let input: ResumeInput = serde_json::from_value(request.input)
                .map_err(|e| ToolError::ExecutionFailed(format!("Invalid input: {e}")))?;
            if input.task_code.trim().is_empty() {
                return Err(ToolError::ExecutionFailed("taskCode is required".into()));
            }
            let message = input
                .message
                .map(|m| m.trim().to_owned())
                .filter(|m| !m.is_empty());
            if message.as_ref().is_some_and(|m| m.chars().count() > 16000) {
                return Err(ToolError::ExecutionFailed("message is too long".into()));
            }
            let value = self
                .ops
                .resume(
                    &assistant,
                    &user_code,
                    &locale,
                    input.task_code.trim(),
                    message,
                    input.answers,
                )
                .await
                .map_err(ToolError::ExecutionFailed)?;
            Ok(ToolExecutionResult::observation(ToolObservation {
                tool_name: self.name().into(),
                output: value.to_string(),
            }))
        }))
    }
}
