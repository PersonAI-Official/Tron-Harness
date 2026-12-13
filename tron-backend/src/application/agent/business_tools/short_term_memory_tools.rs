use std::sync::Arc;

use serde_json::json;

use crate::{
    application::short_term_memory::{ReplaceTodosCommand, ShortTermMemoryService},
    domain::agent::{
        AgentRunContext, Tool, ToolError, ToolExecutionResult, ToolObservation, ToolRequest,
    },
};

pub(super) fn short_term_memory_tools(
    short_term_memory: ShortTermMemoryService,
) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(TodoUpdateTool {
            short_term_memory: short_term_memory.clone(),
            assistant_only: false,
        }),
        Arc::new(TodoUpdateTool {
            short_term_memory,
            assistant_only: true,
        }),
    ]
}

struct TodoUpdateTool {
    short_term_memory: ShortTermMemoryService,
    assistant_only: bool,
}

impl Tool for TodoUpdateTool {
    fn name(&self) -> &str {
        if self.assistant_only {
            "assistant_todo_update"
        } else {
            "todo_update"
        }
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        if self.assistant_only {
            if !context.is_owning_assistant() || !context.workspace_code.trim().is_empty() {
                return Err(ToolError::ExecutionFailed(
                    "PersonAI todo tools require an owning PersonAI without workspaceCode".into(),
                ));
            }
        } else if context.is_owning_assistant()
            || context.execution_workspace_code().trim().is_empty()
        {
            return Err(ToolError::ExecutionFailed(
                "todo_update requires an active workspace execution scope".into(),
            ));
        }
        let command: ReplaceTodosCommand =
            serde_json::from_value(request.input).map_err(|err| {
                ToolError::ExecutionFailed(format!("todo_update input is invalid: {err}"))
            })?;
        let todos = self
            .short_term_memory
            .replace_todos(context, command.todos)
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
        let items: Vec<TodoUpdateOutputItem> = todos
            .into_iter()
            .map(|todo| TodoUpdateOutputItem {
                content: todo.content,
                status: todo.status,
            })
            .collect();
        let output = serde_json::to_string(&json!({
            "count": items.len(),
            "todos": items,
        }))
        .map_err(|_| {
            ToolError::ExecutionFailed("todo_update output serialization failed".into())
        })?;
        Ok(ToolExecutionResult::observation(ToolObservation {
            tool_name: self.name().into(),
            output,
        }))
    }
}

#[derive(serde::Serialize)]
struct TodoUpdateOutputItem {
    content: String,
    status: crate::domain::short_term_memory::TodoStatus,
}
