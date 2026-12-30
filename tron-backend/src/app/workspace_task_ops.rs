//! Host implementation for PersonAI inspection, execution, and recovery of workspace tasks.

use crate::{
    app::{AppState, AppStateInner},
    application::{
        agent::{AgentInvocationService, generate_agent_run_code},
        assistant::workspace_tasks::{WorkspaceTaskAnswer, WorkspaceTaskOps},
        chat::{
            ChatResumeEntry, CreateChatSessionCommand, SendChatMessageCommand,
            SendMessageContext, model_resolution::prepare_send_model_with_host,
        },
        task::TaskService,
    },
    domain::{
        chat::{ChatClientCapabilities, ChatSessionSourceType},
        model_provider::ModelSelection,
        prompt::PromptRuntimeProvider,
        task::{
            CLOSED_STATUS_CODE, IN_PROGRESS_STATUS_CODE, NOT_STARTED_STATUS_CODE, TaskDetail,
            TaskExecutionStatus,
        },
        workspace::WorkspaceStatus,
    },
};
use eliteforge_agent_core as fw;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

pub(super) struct PlatformWorkspaceTaskOps {
    state: Weak<AppStateInner>,
}

impl PlatformWorkspaceTaskOps {
    pub(super) fn new(state: &AppState) -> Self {
        Self {
            state: state.downgrade(),
        }
    }

    fn state(&self) -> Result<AppState, String> {
        AppState::upgrade(&self.state).ok_or_else(|| "Application host is unavailable".into())
    }

    fn load_workspace_task(
        state: &AppState,
        task_code: &str,
    ) -> Result<(TaskDetail, String), String> {
        let task = state
            .tasks
            .get_task(task_code)
            .map_err(|error| format!("Task `{task_code}` could not be loaded: {error:?}"))?;
        if task.owner_assistant_code.is_some() {
            return Err("This is a PersonAI-owned task; use assistant_task_* tools instead".into());
        }
        let Some(workspace_code) = task.workspace_code.clone().filter(|s| !s.trim().is_empty())
        else {
            return Err("Task is not associated with a workspace".into());
        };
        let workspace = state
            .workspaces
            .get_workspace(&workspace_code)
            .map_err(|error| {
                format!("Workspace `{workspace_code}` could not be loaded: {error:?}")
            })?;
        if workspace.status != WorkspaceStatus::Active || workspace.archived_at.is_some() {
            return Err(format!("Workspace `{workspace_code}` is not active"));
        }
        Ok((task, workspace_code))
    }

    fn build_workspace_agent_service(state: &AppState) -> AgentInvocationService {
        AgentInvocationService::new(
            state.workspaces.clone(),
            state.variables.clone(),
            state.skills.clone(),
            state.agent_management.clone(),
            state.agent_runs.clone(),
            state.mcp.clone(),
            state.event_bus.clone(),
            state.agent_model_client.clone(),
            state.agent_tool_registry.clone(),
            state.runtime_http_client.clone(),
        )
        .with_framework_host(state.agent_framework.clone())
        .with_assistant_work_context(state.assistants.clone())
        .with_directory_inspector(Some(Arc::new(
            crate::adapters::outbound::application_directory::GitApplicationDirectoryInspector,
        )))
        .with_short_term_memory(state.short_term_memory.clone())
        .with_active_runs(state.active_runs.clone())
        .with_prompt_service(state.prompts.clone())
        .with_profiles(state.profiles.clone())
    }
}

#[async_trait::async_trait]
impl WorkspaceTaskOps for PlatformWorkspaceTaskOps {
    async fn inspect(
        &self,
        _assistant_code: &str,
        task_code: &str,
        history_limit: usize,
    ) -> Result<Value, String> {
        let state = self.state()?;
        let (task, workspace_code) = Self::load_workspace_task(&state, task_code)?;
        let executions = state
            .tasks
            .list_task_executions(&task.task_code, 1, 5)
            .map_err(|error| format!("Failed to read task executions: {error:?}"))?
            .records;
        let session_code = task.work_session_code.clone().or_else(|| {
            executions
                .first()
                .and_then(|record| record.session_code.clone())
        });

        let session_info = if let Some(code) = session_code.as_deref() {
            let is_running = state.active_runs.snapshot(code).ok().flatten().is_some();
            let chat_session = state.chats.get_session(code).ok();
            let history = match state.agent_framework.storage_framework().await {
                Ok(framework) => match framework.history() {
                    Ok(history_service) => history_service
                        .read_session(
                            code,
                            fw::HistoryQuery {
                                limit: history_limit,
                                cursor: None,
                            },
                        )
                        .await
                        .ok(),
                    Err(_) => None,
                },
                Err(_) => None,
            };
            let pending_interactions = history
                .as_ref()
                .map(|h| {
                    h.pending_interactions
                        .iter()
                        .map(|interaction| {
                            json!({
                                "interactionId": interaction.id.to_string(),
                                "runId": interaction.run_id.to_string(),
                                "prompt": interaction.prompt,
                                "responseSchema": interaction.response_schema,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let recent_runs = history
                .as_ref()
                .map(|h| {
                    h.runs
                        .iter()
                        .rev()
                        .take(5)
                        .map(|run| {
                            json!({
                                "runId": run.id.to_string(),
                                "status": format!("{:?}", run.status),
                                "error": run.error,
                                "startedAtMs": run.started_at_ms,
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let recent_messages = history
                .as_ref()
                .map(|h| {
                    h.records
                        .messages
                        .iter()
                        .rev()
                        .take(history_limit)
                        .rev()
                        .map(|message| {
                            let text = message
                                .content
                                .iter()
                                .filter_map(|block| match block {
                                    fw::HistoryContentBlock::Text { text } => Some(text.as_str()),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join("\n");
                            json!({
                                "role": format!("{:?}", message.role),
                                "text": truncate_text(&text, 1200),
                            })
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let active_framework_runs = history.as_ref().map(|h| h.active_runs.len()).unwrap_or(0);
            Some(json!({
                "sessionCode": code,
                "isRunningInMemory": is_running,
                "activeFrameworkRuns": active_framework_runs,
                "sessionStatus": chat_session.as_ref().map(|s| format!("{:?}", s.status)),
                "lastRunCode": chat_session.as_ref().and_then(|s| s.last_run_code.clone()),
                "lastRunStatus": chat_session.as_ref().and_then(|s| s.last_run_status.clone()),
                "updatedAt": chat_session.as_ref().map(|s| s.updated_at.clone()),
                "pendingInteractions": pending_interactions,
                "recentRuns": recent_runs,
                "recentMessages": recent_messages,
            }))
        } else {
            None
        };

        Ok(json!({
            "taskCode": task.task_code,
            "workspaceCode": workspace_code,
            "title": task.title,
            "description": task.description,
            "status": task.status,
            "priority": format!("{:?}", task.priority),
            "progress": task.progress,
            "agentCode": task.agent_code,
            "modelCode": task.model_code,
            "executionResult": task.execution_result,
            "workSessionCode": task.work_session_code,
            "subtasks": task.subtasks.iter().map(|s| json!({
                "taskCode": s.task_code,
                "title": s.title,
                "status": s.status,
                "progress": s.progress,
            })).collect::<Vec<_>>(),
            "recentExecutions": executions,
            "session": session_info,
        }))
    }

    async fn execute(
        &self,
        assistant_code: &str,
        user_code: &str,
        locale: &str,
        task_code: &str,
    ) -> Result<Value, String> {
        let state = self.state()?;
        let (task, workspace_code) = Self::load_workspace_task(&state, task_code)?;
        if task.archived_at.is_some() {
            return Err("Archived task cannot be executed".into());
        }
        if task.status == CLOSED_STATUS_CODE {
            return Err("Closed task does not need execution".into());
        }
        if let Some(existing_session) = task.work_session_code.as_deref()
            && state
                .active_runs
                .snapshot(existing_session)
                .ok()
                .flatten()
                .is_some()
        {
            return Err(format!(
                "Task `{task_code}` already has an active run in session `{existing_session}`"
            ));
        }

        let execution_status = resolve_execution_status(&state.tasks, &task)?;
        let prompt = state
            .prompts
            .runtime_prompt_text(
                "task.execution",
                &task_execution_runtime_values(&task, &execution_status),
            )
            .map_err(|error| format!("Failed to render task execution prompt: {error:?}"))?
            .ok_or_else(|| "Task execution prompt is disabled or missing".to_owned())?;

        let session = state
            .chats
            .create_session(
                CreateChatSessionCommand {
                    execution_mode: Default::default(),
                    plan_mode: false,
                    workspace_code: Some(workspace_code.clone()),
                    project_code: None,
                    directory_code: None,
                    working_directory_code: None,
                    title: Some(tron_i18n::t!(
                        "tasks.session_title",
                        locale = locale,
                        title = task.title
                    )),
                    task_code: Some(task.task_code.clone()),
                    source_type: Some(ChatSessionSourceType::Task),
                    source_code: Some(task.task_code.clone()),
                    agent_code: Some(task.agent_code.clone()),
                    page_context: None,
                },
                Some(user_code.to_owned()),
            )
            .map_err(|error| format!("Failed to create task session: {error:?}"))?;

        let session_code = session.session_code.clone();
        let run_code = generate_agent_run_code();
        let model_selection = task
            .model_code
            .as_deref()
            .is_none_or(|code| code.trim().is_empty() || code == "PERSON_AI:ROUTE:ChatAuto")
            .then(ModelSelection::auto);
        let request = SendChatMessageCommand {
            annotations: Vec::new(),
            requested_skills: Vec::new(),
            a2ui_action_id: None,
            a2ui_metadata: None,
            run_code: Some(run_code.clone()),
            content: Some(prompt),
            workspace_code: Some(workspace_code),
            task_code: Some(task.task_code.clone()),
            agent_code: Some(task.agent_code.clone()),
            model_selection,
            model_code: task.model_code.clone(),
            system_model_id: task.model_code.clone(),
            reasoning_effort: None,
            page_context: None,
            navigation_domain_code: None,
            limits: None,
            tools: Vec::new(),
            attachments: Vec::new(),
            client_capabilities: Some(ChatClientCapabilities {
                user_input_requests: true,
                ..Default::default()
            }),
            resume: Vec::new(),
            message_sender_override: Some(state.assistants.message_sender(assistant_code)),
        };

        if let Err(error) = state.tasks.confirm_task_session_owner(&task.task_code) {
            let _ = state.chats.delete_session(&session_code);
            return Err(format!("Task ownership check failed: {error:?}"));
        }

        if let Err(error) = dispatch_workspace_task_run(
            &state,
            &task.task_code,
            &session,
            request,
            user_code.to_owned(),
            locale.to_owned(),
            None,
        )
        .await
        {
            let _ = state.chats.delete_session(&session_code);
            return Err(error);
        }

        Ok(json!({
            "taskCode": task.task_code,
            "sessionCode": session_code,
            "runCode": run_code,
            "agentCode": task.agent_code,
            "status": "SUBMITTED",
        }))
    }

    async fn resume(
        &self,
        assistant_code: &str,
        user_code: &str,
        locale: &str,
        task_code: &str,
        message: Option<String>,
        answers: Vec<WorkspaceTaskAnswer>,
    ) -> Result<Value, String> {
        let state = self.state()?;
        let (session_code, run_code) =
            resume_workspace_task(&state, assistant_code, user_code, locale, task_code, message, answers)
                .await?;
        Ok(json!({
            "taskCode": task_code,
            "sessionCode": session_code,
            "runCode": run_code,
            "status": "RESUMED",
        }))
    }
}

pub(super) async fn resume_workspace_task(
    state: &AppState,
    assistant_code: &str,
    user_code: &str,
    locale: &str,
    task_code: &str,
    message: Option<String>,
    answers: Vec<WorkspaceTaskAnswer>,
) -> Result<(String, String), String> {
    let (task, workspace_code) = PlatformWorkspaceTaskOps::load_workspace_task(state, task_code)?;
    if task.archived_at.is_some() {
        return Err("Archived task cannot be resumed".into());
    }
    if task.status == CLOSED_STATUS_CODE {
        return Err("Closed task does not need resume".into());
    }
    let executions = state
        .tasks
        .list_task_executions(&task.task_code, 1, 5)
        .map_err(|error| format!("Failed to read task executions: {error:?}"))?
        .records;
    let session_code = task
        .work_session_code
        .clone()
        .or_else(|| {
            executions
                .first()
                .and_then(|record| record.session_code.clone())
        })
        .ok_or_else(|| {
            "Task has no execution session yet; call assistant_workspace_task_execute instead"
                .to_owned()
        })?;
    if state
        .active_runs
        .snapshot(&session_code)
        .ok()
        .flatten()
        .is_some()
    {
        return Err(format!(
            "Task `{task_code}` session `{session_code}` is already actively running"
        ));
    }

    let session = state
        .chats
        .get_session(&session_code)
        .map_err(|error| format!("Task session `{session_code}` not accessible: {error:?}"))?;
    if session.status != crate::domain::chat::ChatSessionStatus::Active {
        return Err(format!(
            "Task session `{session_code}` is archived; execute the task to create a fresh session"
        ));
    }

    // Close any orphaned Running execution records left behind by a crash/restart.
    for exec in executions
        .iter()
        .filter(|record| record.status == TaskExecutionStatus::Running)
    {
        let _ = state.tasks.finish_task_execution(
            &task.task_code,
            &exec.execution_code,
            TaskExecutionStatus::Failed,
            Some("Interrupted before completion; recovered by PersonAI".into()),
        );
    }

    let resume_entries: Vec<ChatResumeEntry> = answers
        .into_iter()
        .map(|answer| ChatResumeEntry {
            interrupt_id: answer.interaction_id,
            status: "answered".into(),
            payload: answer.value,
        })
        .collect();
    let goal_resume = if resume_entries.is_empty() {
        state
            .short_term_memory
            .get_active_goal(&session_code)
            .ok()
            .flatten()
            .filter(|view| view.goal.status == "PAUSED")
            .map(|view| (view.goal.goal_code, view.goal.revision as u64))
    } else {
        None
    };
    let content = if resume_entries.is_empty() {
        Some(message.unwrap_or_else(|| {
            if goal_resume.is_some() {
                tron_i18n::t!("tron.chat.goal_resume_prompt", locale = locale).into_owned()
            } else {
                tron_i18n::t!(
                    "agent_runtime.assistant.heartbeat.workspace_task_resume_prompt",
                    locale = locale
                )
                .into_owned()
            }
        }))
    } else {
        message
    };

    let run_code = generate_agent_run_code();
    let model_selection = task
        .model_code
        .as_deref()
        .is_none_or(|code| code.trim().is_empty() || code == "PERSON_AI:ROUTE:ChatAuto")
        .then(ModelSelection::auto);
    let request = SendChatMessageCommand {
        annotations: Vec::new(),
        requested_skills: Vec::new(),
        a2ui_action_id: None,
        a2ui_metadata: None,
        run_code: Some(run_code.clone()),
        content,
        workspace_code: Some(workspace_code),
        task_code: Some(task.task_code.clone()),
        agent_code: session
            .agent_code
            .clone()
            .or_else(|| Some(task.agent_code.clone())),
        model_selection,
        model_code: task.model_code.clone(),
        system_model_id: task.model_code.clone(),
        reasoning_effort: None,
        page_context: None,
        navigation_domain_code: None,
        limits: None,
        tools: Vec::new(),
        attachments: Vec::new(),
        client_capabilities: Some(ChatClientCapabilities {
            user_input_requests: true,
            ..Default::default()
        }),
        resume: resume_entries,
        message_sender_override: Some(state.assistants.message_sender(assistant_code)),
    };

    dispatch_workspace_task_run(
        state,
        &task.task_code,
        &session,
        request,
        user_code.to_owned(),
        locale.to_owned(),
        goal_resume,
    )
    .await?;

    Ok((session_code, run_code))
}

async fn dispatch_workspace_task_run(
    state: &AppState,
    task_code: &str,
    session: &crate::domain::chat::ChatSession,
    request: SendChatMessageCommand,
    user_code: String,
    locale: String,
    goal_resume: Option<(String, u64)>,
) -> Result<(), String> {
    let session_code = session.session_code.clone();
    let run_code = request
        .run_code
        .clone()
        .unwrap_or_else(generate_agent_run_code);
    let effective_agent_code = request
        .agent_code
        .as_deref()
        .or(session.agent_code.as_deref())
        .filter(|code| !code.trim().is_empty())
        .unwrap_or("main-agent");
    let resolved_runtime = state
        .agent_management
        .resolve_workspace_agent_runtime(&session.workspace_code, Some(effective_agent_code))
        .map_err(|error| format!("Agent runtime resolution failed: {error:?}"))?;
    let prepared_model = prepare_send_model_with_host(
        &state.models,
        &state.model_providers,
        &state.agent_management,
        Some(&state.agent_framework),
        session,
        &request,
        &resolved_runtime,
    )
    .map_err(|error| format!("Model preparation failed: {error:?}"))?;
    state
        .model_providers
        .record_requested_runtime_snapshot(
            Some(&run_code),
            &session_code,
            &session.workspace_code,
            &prepared_model.config,
        )
        .map_err(|error| format!("Failed to record runtime snapshot: {error}"))?;
    let resolved_model = crate::adapters::outbound::model::with_person_ai_conversation(
        prepared_model.config,
        &session_code,
        Some(&run_code),
    );
    state
        .tasks
        .begin_task_execution(task_code, &session_code, &run_code)
        .map_err(|error| format!("Failed to begin task execution: {error:?}"))?;

    let chats = state.chats.clone();
    let tasks = state.tasks.clone();
    let presentation = state.agent_presentation.clone();
    let agent_service = PlatformWorkspaceTaskOps::build_workspace_agent_service(state)
        .with_auto_model_route(prepared_model.auto_route, prepared_model.auto_router);
    let agent_service = match tasks.get_task(task_code).ok().map(|task| task.timezone) {
        Some(time_zone) => agent_service.with_time_zone(time_zone),
        None => agent_service,
    };
    let task_code_owned = task_code.to_owned();
    let session_code_for_task = session_code.clone();
    let run_code_for_task = run_code.clone();
    let (admitted, admission) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let result = chats
            .send_background_goal_message(
                &session_code_for_task,
                request,
                SendMessageContext {
                    resolved_model,
                    user_code: Some(user_code),
                    locale: Some(locale),
                    llm_runtime: None,
                    agent: agent_service,
                },
                &presentation,
                Some(admitted),
                goal_resume,
            )
            .await;
        let completion = match &result {
            Ok(result) => {
                let status = if matches!(result.run.status, "COMPLETED" | "AWAITING_USER_INPUT") {
                    TaskExecutionStatus::Success
                } else {
                    TaskExecutionStatus::Failed
                };
                tasks.finish_task_execution(
                    &task_code_owned,
                    &run_code_for_task,
                    status,
                    Some(result.run.final_output.clone()),
                )
            }
            Err(error) => tasks.finish_task_execution(
                &task_code_owned,
                &run_code_for_task,
                TaskExecutionStatus::Failed,
                Some(format!("{error:?}")),
            ),
        };
        if let Err(error) = completion {
            tracing::error!(
                task_code = %task_code_owned,
                execution_code = %run_code_for_task,
                ?error,
                "Workspace task execution result persistence failed"
            );
        }
    });

    if admission.await.is_err() {
        return Err("Workspace task execution failed before admission".into());
    }
    Ok(())
}

fn resolve_execution_status(tasks: &TaskService, task: &TaskDetail) -> Result<String, String> {
    if task.status != NOT_STARTED_STATUS_CODE {
        return Ok(task.status.clone());
    }
    let flow = tasks
        .get_task_flow(&task.flow_code)
        .map_err(|error| format!("Task flow lookup failed: {error:?}"))?;
    Ok(flow
        .statuses
        .iter()
        .find(|status| status.status_code == IN_PROGRESS_STATUS_CODE)
        .or_else(|| {
            flow.statuses.iter().find(|status| {
                status.status_code != NOT_STARTED_STATUS_CODE
                    && status.status_code != CLOSED_STATUS_CODE
            })
        })
        .map(|status| status.status_code.clone())
        .unwrap_or_else(|| task.status.clone()))
}

fn task_execution_runtime_values(
    task: &TaskDetail,
    execution_status: &str,
) -> HashMap<PromptRuntimeProvider, Value> {
    let description = task
        .description
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("No description provided.");
    let source_url = task
        .source_url
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("None");
    let due_line = task
        .due_at
        .and_then(|ms| crate::shared::time::format_millis_in_time_zone(ms, &task.timezone))
        .map(|formatted| format!("\nDeadline: {formatted}"))
        .unwrap_or_default();
    let task_context = format!(
        "Task code: {}\nTitle: {}\nType: {:?}\nStatus: {:?}\nPriority: {:?}\nProgress: {}%\nTimezone: {}{}\nSource type: {:?}\nSource URL: {}\n\nDescription:\n{}",
        task.task_code,
        task.title,
        task.task_type,
        execution_status,
        task.priority,
        task.progress,
        task.timezone,
        due_line,
        task.source_type,
        source_url,
        description,
    );
    HashMap::from([(
        PromptRuntimeProvider::TaskContext,
        Value::String(task_context),
    )])
}

fn truncate_text(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}
