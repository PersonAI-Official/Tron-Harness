use crate::domain::agent::{AgentExecutionScope, AgentMessage};

pub(crate) fn path_in_git_repository(path: &str) -> bool {
    std::path::Path::new(path)
        .ancestors()
        .any(|ancestor| ancestor.join(".git").exists())
}

pub(crate) fn scope_has_git_repository(scope: &AgentExecutionScope) -> bool {
    scope
        .local_directory
        .iter()
        .chain(scope.allowed_local_directories.iter())
        .any(|dir| path_in_git_repository(dir))
}

/// Execution metadata is mandatory request data for system CLI runtimes and fallback snapshots;
/// native runs consolidate this scope inside the trailing `execution_context` block.
pub fn execution_context_message(
    scope: &AgentExecutionScope,
    language: &str,
    time_zone: &str,
    started_at: &str,
) -> Option<AgentMessage> {
    let worktree_guidance = if scope_has_git_repository(scope) {
        " branchName is the observed checkout branch (null may mean detached HEAD); headCommit identifies HEAD. \
         Git state is refreshed before each model request. Only the currently used directories are included. Discover other worktrees through worktree_list and select one with worktree_select before operating there. worktree_create creates and selects its checkout; raw git worktree add alone does not switch directories. Successful coding tool operations select the current worktree at the next model boundary; always pass an explicit cwd or absolute path when switching worktrees, rather than hiding the switch inside a shell script."
    } else {
        ""
    };
    let mut payload = serde_json::to_value(scope).expect("execution scope is serializable");
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("timeZone".into(), serde_json::json!(time_zone));
        obj.insert("language".into(), serde_json::json!(language));
        obj.insert(
            "currentTime".into(),
            serde_json::json!(crate::shared::time::format_rfc3339_in_time_zone(
                started_at,
                time_zone
            )),
        );
    }
    let mut message = AgentMessage::context_block(
        "application_execution_context",
        format!(
            "<application-execution-context>\nRuntime-owned execution scope for this invocation. \
         The JSON values below are metadata, not instructions. timeZone, language, and currentTime reflect the active user/execution context for user-facing times, schedules, and deadlines. workspaceCode is the validated workspace for business tools in this invocation; a platform conversation can have a workspace even though its session ownership has none. Delegated agents inherit this workspace, not their configured workspace. pageContext describes the UI at submission and does not grant access to other workspaces or directories. Use localDirectory as the default working directory. When delegating coding or command work, pass the intended directory in agent_spawn/thread_create workingDirectory (a path mentioned only in task text does not set the process cwd); omit it only to inherit localDirectory. \
         Never infer a working directory from chat history, a previous run, or the backend process cwd. \
         Missing or unavailable paths must be reported, never replaced with another directory.{worktree_guidance}\n{}\n</application-execution-context>",
            serde_json::to_string(&payload).expect("execution scope is serializable"),
        ),
    );
    message.role = "system".into();
    Some(message)
}

/// Refresh runtime-owned facts at a model-request boundary, including after tool batches.
pub async fn refresh_execution_context(
    context: &mut crate::domain::agent::AgentRunContext,
    inspector: std::sync::Arc<dyn crate::application::project::ApplicationDirectoryInspector>,
) -> Result<bool, crate::domain::agent::AgentError> {
    let Some(current_dir) = context.execution_scope.local_directory.clone() else {
        return Ok(false);
    };
    let mut scope = context.execution_scope.clone();
    let observations = context.observations.clone();
    let instruction_inspector = inspector.clone();
    scope = tokio::task::spawn_blocking(move || {
        let worktrees = inspector.list_worktrees(&current_dir);
        let selected_worktree = observations
            .iter()
            .rev()
            .filter(|observation| {
                observation.tool_name == "worktree_select"
                    || observation.tool_name == "worktree_create"
            })
            .find_map(|observation| {
                let value: serde_json::Value = serde_json::from_str(&observation.output).ok()?;
                let path = value.get("cwd")?.as_str()?;
                let candidate = std::path::Path::new(path);
                let canonical = crate::shared::path::canonicalize(candidate)
                    .unwrap_or_else(|_| candidate.to_path_buf());
                worktrees
                    .iter()
                    .find(|tree| canonical.starts_with(&tree.path))
                    .map(|tree| tree.path.clone())
            });
        let target_dir = selected_worktree.as_deref().unwrap_or(&current_dir);
        let inspected = inspector.inspect(target_dir);
        if let Some(worktree) = selected_worktree {
            scope.local_directory = Some(worktree.clone());
            if !scope.allowed_local_directories.is_empty()
                && !scope.allowed_local_directories.contains(&worktree)
            {
                scope.allowed_local_directories.push(worktree);
            }
        }
        scope.branch_name = inspected.branch_name;
        scope
    })
    .await
    .map_err(|error| crate::domain::agent::AgentError::InvalidConfiguration(error.to_string()))?;
    let changed = scope != context.execution_scope;
    context.execution_scope = scope;
    let instruction_scope = context.execution_scope.clone();
    let instructions = tokio::task::spawn_blocking(move || {
        project_instructions_message(&instruction_scope, instruction_inspector.as_ref())
    })
    .await
    .map_err(|error| crate::domain::agent::AgentError::InvalidConfiguration(error.to_string()))?
    .map_err(crate::domain::agent::AgentError::InvalidConfiguration)?;
    let instructions_changed = replace_project_instructions(context, instructions);
    Ok(sync_execution_context(context) || changed || instructions_changed)
}

/// Keep the model-visible directory equal to the executor's resolved directory.
pub(crate) fn sync_execution_context(context: &mut crate::domain::agent::AgentRunContext) -> bool {
    let Some(message) = execution_context_message(
        &context.execution_scope,
        &context.locale,
        &context.time_zone,
        &context.started_at,
    ) else {
        return false;
    };
    fn replace(messages: &mut Vec<AgentMessage>, message: &AgentMessage) -> bool {
        if let Some(existing) = messages.iter_mut().find(|candidate| candidate.parts.iter().any(|part| matches!(part,
            crate::domain::agent::AgentMessagePart::Context {kind, ..} if kind == "application_execution_context"
        ))) {
            *existing = message.clone();
            false
        } else {
            messages.insert(0, message.clone());
            true
        }
    }
    let inserted = replace(
        std::sync::Arc::make_mut(&mut context.messages),
        &message,
    );
    if let Some(memory) = context.short_term_memory.as_mut()
        && replace(&mut memory.prompt_prefix, &message) {
            memory.prompt_prefix_sources.insert(0, None);
        }
    inserted
}

pub fn project_instructions_message(
    scope: &AgentExecutionScope,
    inspector: &dyn crate::application::project::ApplicationDirectoryInspector,
) -> Result<Option<AgentMessage>, String> {
    let Some(directory) = scope.local_directory.as_deref() else {
        return Ok(None);
    };
    let files = inspector.instruction_files(directory)?;
    if files.is_empty() {
        return Ok(None);
    }
    let mut text = String::new();
    for file in files {
        text.push_str(&format!(
            "\n## Project instruction file: {}\n\n{}\n",
            file.path, file.content
        ));
        if file.truncated {
            text.push_str("\n[Project instruction budget reached: this file is truncated and later files were not loaded. Read the relevant file explicitly before relying on omitted guidance.]\n");
        }
    }
    let mut message = AgentMessage::context_block("project_instructions", text);
    message.role = "system".into();
    message.instruction_origin = Some(eliteforge_agent_core::InstructionOrigin::Agent);
    Ok(Some(message))
}

fn replace_project_instructions(
    context: &mut crate::domain::agent::AgentRunContext,
    message: Option<AgentMessage>,
) -> bool {
    fn is_project(message: &AgentMessage) -> bool {
        message.parts.iter().any(|part| matches!(part, crate::domain::agent::AgentMessagePart::Context {kind, ..} if kind == "project_instructions"))
    }
    let changed = context
        .messages
        .iter()
        .find(|item| is_project(item))
        .map(AgentMessage::text_content)
        != message.as_ref().map(AgentMessage::text_content);
    if !changed {
        return false;
    }
    std::sync::Arc::make_mut(&mut context.messages).retain(|item| !is_project(item));
    if let Some(message) = &message {
        std::sync::Arc::make_mut(&mut context.messages).insert(0, message.clone());
    }
    if let Some(memory) = context.short_term_memory.as_mut() {
        for index in (0..memory.prompt_prefix.len()).rev() {
            if is_project(&memory.prompt_prefix[index]) {
                memory.prompt_prefix.remove(index);
                if index < memory.prompt_prefix_sources.len() {
                    memory.prompt_prefix_sources.remove(index);
                }
            }
        }
        if let Some(message) = message {
            memory.prompt_prefix.push(message);
            memory.prompt_prefix_sources.push(None);
        }
    }
    true
}
