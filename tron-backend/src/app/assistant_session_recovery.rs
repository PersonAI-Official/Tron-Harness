//! Deterministic heartbeat recovery pass for recently failed or stalled sessions.
//!
//! Covers all four active session kinds within the 24-hour recovery window without
//! probing provider balances or waking the heartbeat LLM:
//! - Workspace chat sessions (`Manual` / `PackPage`, including paused Goal sessions) — main assistant only
//! - Workspace task sessions (`workspace_task_failed` / `workspace_task_stalled`) — main assistant only
//! - Collaboration threads (`Failed`) — scoped to the owning assistant
//! - PersonAI's own failed events/sessions (`UserMessage` / `TaskReminder` / `ThreadFeedback`)
//!
//! Each failure episode is retried up to `SESSION_RECOVERY_MAX_ATTEMPTS` times with
//! bounded backoff. Exhausted targets are emitted as structured heartbeat findings so
//! PersonAI can notify the user instead of retrying forever.

use crate::{
    app::{AppState, workspace_task_ops},
    application::{
        agent::{AgentInvocationService, AssistantThreadRecoveryRequest, generate_agent_run_code},
        assistant::{AssistantEventInput, heartbeat_gate::HeartbeatCheckContext},
        chat::{SendMessageContext, model_resolution::prepare_send_model_with_host},
    },
    domain::{
        assistant::{
            AssistantEvent, AssistantEventSource, AssistantEventStatus, HeartbeatCheckFinding,
            SESSION_RECOVERY_MAX_ATTEMPTS, SESSION_RECOVERY_PRUNE_AGE_MS,
            SESSION_RECOVERY_WINDOW_MS, SessionRecoveryState, SessionRecoveryTargetKind,
            is_non_retryable_failure, recovery_backoff_ms,
        },
        chat::{ChatSession, ChatSessionSourceType, ChatSessionStatus},
        model_provider::ModelSelection,
        task::{CLOSED_STATUS_CODE, NOT_STARTED_STATUS_CODE, TaskExecutionStatus},
        workspace::{WorkspaceListQuery, WorkspaceStatus},
    },
};
use eliteforge_agent_core as fw;
use std::{collections::BTreeSet, sync::Arc};
use tron_i18n::t;

const MAX_AUTO_RECOVERIES_PER_KIND: usize = 10;
const MAX_ERROR_CHARS: usize = 240;
const ORPHANED_RUNNING_GRACE_MS: i64 = 30_000;

#[derive(Debug, Default)]
pub(super) struct SessionRecoveryReport {
    pub resumed_count: usize,
    pub exhausted_findings: Vec<HeartbeatCheckFinding>,
    pub handled_task_codes: BTreeSet<String>,
    pub handled_thread_ids: BTreeSet<String>,
}

enum EpisodeDecision {
    Skip,
    CoolingDown,
    Retry {
        origin_failed_run_id: String,
        first_failed_at: i64,
        next_attempt: u32,
    },
    Exhausted {
        state: SessionRecoveryState,
    },
}

pub(super) async fn run_recovery_pass(
    state: &AppState,
    context: &HeartbeatCheckContext,
) -> SessionRecoveryReport {
    if let Err(error) = state
        .assistants
        .prune_session_recovery_states(context.now_ms - SESSION_RECOVERY_PRUNE_AGE_MS)
    {
        tracing::warn!(%error, "Failed to prune expired session recovery states");
    }

    let mut report = SessionRecoveryReport::default();
    let history_service = match state.agent_framework.storage_framework().await {
        Ok(framework) => framework.history().ok(),
        Err(_) => None,
    };

    if context.is_main {
        recover_chat_sessions(state, context, history_service.as_ref(), &mut report).await;
        recover_workspace_tasks(state, context, history_service.as_ref(), &mut report).await;
    }
    recover_threads(state, context, history_service.as_ref(), &mut report).await;
    recover_assistant_events(state, context, history_service.as_ref(), &mut report).await;

    report
}

struct EpisodeObservation<'a> {
    target_kind: SessionRecoveryTargetKind,
    target_id: &'a str,
    latest_failed_run_id: &'a str,
    failed_at_ms: i64,
    error_code: Option<&'a str>,
    error_message: Option<&'a str>,
}

struct RecoveryAttemptRecord<'a> {
    target_kind: SessionRecoveryTargetKind,
    target_id: &'a str,
    origin_failed_run_id: String,
    last_failed_run_id: String,
    recovery_run_id: String,
    attempt_count: u32,
    first_failed_at: i64,
    last_error: Option<&'a str>,
}

fn evaluate_episode(
    state: &AppState,
    context: &HeartbeatCheckContext,
    observation: EpisodeObservation<'_>,
) -> EpisodeDecision {
    let EpisodeObservation {
        target_kind,
        target_id,
        latest_failed_run_id,
        failed_at_ms,
        error_code,
        error_message,
    } = observation;
    if context.now_ms.saturating_sub(failed_at_ms) > SESSION_RECOVERY_WINDOW_MS {
        let _ = state
            .assistants
            .delete_session_recovery_state(target_kind, target_id);
        return EpisodeDecision::Skip;
    }
    if is_non_retryable_failure(error_code, error_message) {
        return EpisodeDecision::Skip;
    }
    let existing = state
        .assistants
        .get_session_recovery_state(target_kind, target_id)
        .ok()
        .flatten();
    if let Some(existing) = existing {
        let same_recovery_run = existing.last_recovery_run_id.as_deref() == Some(latest_failed_run_id);
        let same_failed_run = existing.last_failed_run_id == latest_failed_run_id;
        if same_recovery_run || same_failed_run {
            if existing.attempt_count >= SESSION_RECOVERY_MAX_ATTEMPTS {
                let mut exhausted = existing;
                exhausted.last_failed_run_id = latest_failed_run_id.to_owned();
                if let Some(err) = error_message {
                    exhausted.last_error = Some(truncate_chars(err, MAX_ERROR_CHARS));
                }
                if exhausted.exhausted_at.is_none() {
                    exhausted.exhausted_at = Some(context.now_ms);
                }
                exhausted.updated_at = context.now_ms;
                let _ = state.assistants.save_session_recovery_state(&exhausted);
                return EpisodeDecision::Exhausted { state: exhausted };
            }
            if existing
                .next_retry_at
                .is_some_and(|retry_at| retry_at > context.now_ms)
            {
                return EpisodeDecision::CoolingDown;
            }
            return EpisodeDecision::Retry {
                origin_failed_run_id: existing.origin_failed_run_id,
                first_failed_at: existing.first_failed_at,
                next_attempt: existing.attempt_count.saturating_add(1),
            };
        }
    }
    EpisodeDecision::Retry {
        origin_failed_run_id: latest_failed_run_id.to_owned(),
        first_failed_at: failed_at_ms,
        next_attempt: 1,
    }
}

fn record_recovery_attempt(
    state: &AppState,
    context: &HeartbeatCheckContext,
    record: RecoveryAttemptRecord<'_>,
) {
    let delay = recovery_backoff_ms(record.attempt_count);
    let next = SessionRecoveryState {
        target_kind: record.target_kind,
        target_id: record.target_id.to_owned(),
        assistant_code: context.assistant_code.clone(),
        origin_failed_run_id: record.origin_failed_run_id,
        last_failed_run_id: record.last_failed_run_id,
        last_recovery_run_id: Some(record.recovery_run_id),
        attempt_count: record.attempt_count,
        first_failed_at: record.first_failed_at,
        last_attempt_at: Some(context.now_ms),
        next_retry_at: Some(context.now_ms.saturating_add(delay)),
        last_error: record
            .last_error
            .map(|text| truncate_chars(text, MAX_ERROR_CHARS)),
        exhausted_at: None,
        updated_at: context.now_ms,
    };
    if let Err(error) = state.assistants.save_session_recovery_state(&next) {
        tracing::warn!(
            target_kind = record.target_kind.as_storage_str(),
            target_id = record.target_id,
            %error,
            "Failed to persist session recovery state"
        );
    }
}

fn active_workspace_codes(state: &AppState) -> Vec<String> {
    state
        .workspaces
        .list_workspace_options(WorkspaceListQuery {
            include_archived: Some(false),
            search: None,
            status: Some(WorkspaceStatus::Active),
            root_only: None,
        })
        .map(|options| options.into_iter().map(|opt| opt.workspace_code).collect())
        .unwrap_or_default()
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

async fn recover_chat_sessions(
    state: &AppState,
    context: &HeartbeatCheckContext,
    history_service: Option<&fw::HistoryService>,
    report: &mut SessionRecoveryReport,
) {
    let mut resumed = 0usize;
    for workspace_code in active_workspace_codes(state) {
        let Ok(sessions) = state.chats.list_sessions_in_workspace(&workspace_code, None) else {
            continue;
        };
        for session in sessions {
            if session.status != ChatSessionStatus::Active
                || !matches!(
                    session.source_type,
                    ChatSessionSourceType::Manual | ChatSessionSourceType::PackPage
                )
            {
                continue;
            }
            if session.user_code.as_deref() != Some(context.user_code.as_str()) {
                continue;
            }
            if state
                .active_runs
                .snapshot(&session.session_code)
                .ok()
                .flatten()
                .is_some()
            {
                continue;
            }
            if !matches!(
                session.last_run_status.as_deref(),
                Some("FAILED" | "RUNNING")
            ) {
                continue;
            }
            let updated_ms = parse_rfc3339_ms(&session.updated_at).unwrap_or(context.now_ms);
            if context.now_ms.saturating_sub(updated_ms) > SESSION_RECOVERY_WINDOW_MS {
                continue;
            }
            let history = if let Some(service) = history_service {
                service
                    .read_session(
                        &session.session_code,
                        fw::HistoryQuery {
                            limit: 5,
                            cursor: None,
                        },
                    )
                    .await
                    .ok()
            } else {
                None
            };
            if history
                .as_ref()
                .is_some_and(|h| !h.pending_interactions.is_empty())
            {
                continue;
            }
            let last_history_run = history.as_ref().and_then(|h| h.runs.last());
            if let Some(run) = last_history_run {
                if !matches!(run.status, fw::HistoryStatus::Failed | fw::HistoryStatus::Running) {
                    continue;
                }
                if run.status == fw::HistoryStatus::Running
                    && let Ok(started_ms) = i64::try_from(run.started_at_ms)
                    && context.now_ms.saturating_sub(started_ms) < ORPHANED_RUNNING_GRACE_MS
                {
                    continue;
                }
            }
            if state
                .chats
                .ensure_session_directory_available(&session.session_code)
                .is_err()
            {
                continue;
            }
            let last_run_code = session
                .last_run_code
                .clone()
                .or_else(|| last_history_run.map(|run| run.id.to_string()));
            let Some(last_run_code) = last_run_code else {
                continue;
            };
            let agent_run = state.agent_runs.get_run(&last_run_code).ok();
            let error_code = agent_run
                .as_ref()
                .and_then(|record| record.error_code.as_deref());
            let error_message = last_history_run
                .and_then(|run| run.error.as_deref())
                .or_else(|| {
                    agent_run
                        .as_ref()
                        .and_then(|record| record.error_message.as_deref())
                });
            let failed_at_ms = last_history_run
                .and_then(|run| run.finished_at_ms.or(Some(run.started_at_ms)))
                .and_then(|ms| i64::try_from(ms).ok())
                .unwrap_or(updated_ms);

            match evaluate_episode(
                state,
                context,
                EpisodeObservation {
                    target_kind: SessionRecoveryTargetKind::ChatSession,
                    target_id: &session.session_code,
                    latest_failed_run_id: &last_run_code,
                    failed_at_ms,
                    error_code,
                    error_message,
                },
            ) {
                EpisodeDecision::Skip | EpisodeDecision::CoolingDown => {}
                EpisodeDecision::Exhausted { state: rec } => {
                    report.exhausted_findings.push(HeartbeatCheckFinding {
                        kind: "chat_session_recovery_failed".into(),
                        id: session.session_code.clone(),
                        title: session.title.clone(),
                        status: "FAILED".into(),
                        detail: Some(format!(
                            "workspaceCode={}, sessionCode={}, recoveryAttempts={}/{}, error={}",
                            session.workspace_code,
                            session.session_code,
                            rec.attempt_count,
                            SESSION_RECOVERY_MAX_ATTEMPTS,
                            rec.last_error.as_deref().unwrap_or("")
                        )),
                        updated_at: Some(format!(
                            "{}:exhausted:{}",
                            rec.origin_failed_run_id, rec.attempt_count
                        )),
                    });
                }
                EpisodeDecision::Retry {
                    origin_failed_run_id,
                    first_failed_at,
                    next_attempt,
                } => {
                    if resumed >= MAX_AUTO_RECOVERIES_PER_KIND {
                        continue;
                    }
                    let model_code = agent_run
                        .as_ref()
                        .map(|record| record.model_code.clone())
                        .filter(|code| {
                            let trimmed = code.trim();
                            !trimmed.is_empty() && trimmed != "SYSTEM_AGENT_MODEL"
                        });
                    let reasoning_effort = agent_run.as_ref().and_then(|r| r.reasoning_effort);
                    match Box::pin(dispatch_chat_session_recovery(
                        state,
                        context,
                        &session,
                        model_code,
                        reasoning_effort,
                    ))
                    .await
                    {
                        Ok(recovery_run_code) => {
                            record_recovery_attempt(
                                state,
                                context,
                                RecoveryAttemptRecord {
                                    target_kind: SessionRecoveryTargetKind::ChatSession,
                                    target_id: &session.session_code,
                                    origin_failed_run_id,
                                    last_failed_run_id: last_run_code,
                                    recovery_run_id: recovery_run_code,
                                    attempt_count: next_attempt,
                                    first_failed_at,
                                    last_error: error_message,
                                },
                            );
                            resumed += 1;
                            report.resumed_count += 1;
                        }
                        Err(error) => {
                            tracing::warn!(
                                session_code = %session.session_code,
                                %error,
                                "Heartbeat chat session recovery failed to dispatch"
                            );
                            record_recovery_attempt(
                                state,
                                context,
                                RecoveryAttemptRecord {
                                    target_kind: SessionRecoveryTargetKind::ChatSession,
                                    target_id: &session.session_code,
                                    origin_failed_run_id,
                                    last_failed_run_id: last_run_code.clone(),
                                    recovery_run_id: last_run_code,
                                    attempt_count: next_attempt,
                                    first_failed_at,
                                    last_error: Some(&error),
                                },
                            );
                        }
                    }
                }
            }
        }
    }
}

async fn dispatch_chat_session_recovery(
    state: &AppState,
    context: &HeartbeatCheckContext,
    session: &ChatSession,
    last_model_code: Option<String>,
    last_reasoning_effort: Option<crate::domain::reasoning::ReasoningEffort>,
) -> Result<String, String> {
    let goal_resume = state
        .short_term_memory
        .get_active_goal(&session.session_code)
        .ok()
        .flatten()
        .filter(|view| view.goal.status == "PAUSED")
        .map(|view| (view.goal.goal_code, view.goal.revision as u64));
    let content = if goal_resume.is_some() {
        t!(
            "tron.chat.goal_resume_prompt",
            locale = context.locale.as_str()
        )
        .into_owned()
    } else {
        t!(
            "agent_runtime.assistant.heartbeat.session_recovery_prompt",
            locale = context.locale.as_str()
        )
        .into_owned()
    };
    let run_code = generate_agent_run_code();
    let mut request = state
        .chats
        .native_resume_command(
            &session.session_code,
            Vec::new(),
            last_model_code.clone(),
            last_reasoning_effort,
        )
        .map_err(|error| format!("Failed to build resume command: {error}"))?;
    request.run_code = Some(run_code.clone());
    request.content = Some(content);
    if request.model_selection.is_none()
        && last_model_code
            .as_deref()
            .is_none_or(|code| code.trim().is_empty())
    {
        request.model_selection = Some(ModelSelection::auto());
    }
    request.message_sender_override = Some(state.assistants.message_sender(&context.assistant_code));
    let effective_agent_code = session
        .agent_code
        .as_deref()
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
            &session.session_code,
            &session.workspace_code,
            &prepared_model.config,
        )
        .map_err(|error| format!("Failed to record runtime snapshot: {error}"))?;
    let resolved_model = crate::adapters::outbound::model::with_person_ai_conversation(
        prepared_model.config,
        &session.session_code,
        Some(&run_code),
    );
    let chats = state.chats.clone();
    let presentation = state.agent_presentation.clone();
    let agent_service = build_workspace_agent_service(state)
        .with_auto_model_route(prepared_model.auto_route, prepared_model.auto_router);
    let agent_service = match state.session_time_zone(session) {
        Some(time_zone) => agent_service.with_time_zone(time_zone),
        None => agent_service,
    };
    let session_code = session.session_code.clone();
    let user_code = context.user_code.clone();
    let locale = context.locale.clone();
    let (admitted, admission) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let _ = chats
            .send_background_goal_message(
                &session_code,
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
    });
    if admission.await.is_err() {
        return Err("Chat session recovery failed before admission".into());
    }
    Ok(run_code)
}

async fn recover_workspace_tasks(
    state: &AppState,
    context: &HeartbeatCheckContext,
    history_service: Option<&fw::HistoryService>,
    report: &mut SessionRecoveryReport,
) {
    let workspaces = active_workspace_codes(state);
    if workspaces.is_empty() {
        return;
    }
    let Ok(open_tasks) = state.tasks.open_workspace_tasks(&workspaces) else {
        return;
    };
    let mut resumed = 0usize;
    for task in open_tasks {
        if task.status == NOT_STARTED_STATUS_CODE || task.status == CLOSED_STATUS_CODE {
            continue;
        }
        let Ok(page) = state.tasks.list_task_executions(&task.task_code, 1, 1) else {
            continue;
        };
        let latest_execution = page.records.into_iter().next();
        let Some(session_code) = task.work_session_code.clone().or_else(|| {
            latest_execution
                .as_ref()
                .and_then(|record| record.session_code.clone())
        }) else {
            continue;
        };
        if state
            .active_runs
            .snapshot(&session_code)
            .ok()
            .flatten()
            .is_some()
        {
            continue;
        }
        let chat_session = state.chats.get_session(&session_code).ok();
        let last_run_status = chat_session
            .as_ref()
            .and_then(|s| s.last_run_status.as_deref());
        let is_failed = latest_execution
            .as_ref()
            .is_some_and(|exec| exec.status == TaskExecutionStatus::Failed)
            || last_run_status == Some("FAILED");
        let is_stalled = latest_execution
            .as_ref()
            .is_some_and(|exec| exec.status == TaskExecutionStatus::Running)
            || last_run_status == Some("RUNNING");
        if !is_failed && !is_stalled {
            continue;
        }
        let history = if let Some(service) = history_service {
            service
                .read_session(
                    &session_code,
                    fw::HistoryQuery {
                        limit: 5,
                        cursor: None,
                    },
                )
                .await
                .ok()
        } else {
            None
        };
        if history
            .as_ref()
            .is_some_and(|h| !h.pending_interactions.is_empty())
        {
            continue;
        }
        let last_history_run = history.as_ref().and_then(|h| h.runs.last());
        if let Some(run) = last_history_run {
            if matches!(
                run.status,
                fw::HistoryStatus::Completed
                    | fw::HistoryStatus::Waiting
                    | fw::HistoryStatus::Interrupted
            ) {
                continue;
            }
            if run.status == fw::HistoryStatus::Running
                && let Ok(started_ms) = i64::try_from(run.started_at_ms)
                && context.now_ms.saturating_sub(started_ms) < ORPHANED_RUNNING_GRACE_MS
            {
                continue;
            }
        }
        let last_run_code = chat_session
            .as_ref()
            .and_then(|s| s.last_run_code.clone())
            .or_else(|| latest_execution.as_ref().map(|e| e.execution_code.clone()))
            .or_else(|| last_history_run.map(|run| run.id.to_string()));
        let Some(last_run_code) = last_run_code else {
            continue;
        };
        let agent_run = state.agent_runs.get_run(&last_run_code).ok();
        let error_code = agent_run
            .as_ref()
            .and_then(|record| record.error_code.as_deref());
        let error_message = last_history_run
            .and_then(|run| run.error.as_deref())
            .or_else(|| {
                latest_execution
                    .as_ref()
                    .and_then(|exec| exec.summary.as_deref())
            })
            .or_else(|| {
                agent_run
                    .as_ref()
                    .and_then(|record| record.error_message.as_deref())
            });
        let failed_at_ms = last_history_run
            .and_then(|run| run.finished_at_ms.or(Some(run.started_at_ms)))
            .and_then(|ms| i64::try_from(ms).ok())
            .or_else(|| {
                chat_session
                    .as_ref()
                    .and_then(|s| parse_rfc3339_ms(&s.updated_at))
            })
            .or_else(|| parse_rfc3339_ms(&task.updated_at))
            .unwrap_or(context.now_ms);

        match evaluate_episode(
            state,
            context,
            EpisodeObservation {
                target_kind: SessionRecoveryTargetKind::WorkspaceTask,
                target_id: &task.task_code,
                latest_failed_run_id: &last_run_code,
                failed_at_ms,
                error_code,
                error_message,
            },
        ) {
            EpisodeDecision::Skip => {}
            EpisodeDecision::CoolingDown => {
                report.handled_task_codes.insert(task.task_code.clone());
            }
            EpisodeDecision::Exhausted { state: rec } => {
                report.handled_task_codes.insert(task.task_code.clone());
                report.exhausted_findings.push(HeartbeatCheckFinding {
                    kind: "workspace_task_failed".into(),
                    id: task.task_code.clone(),
                    title: task.title.clone(),
                    status: task.status.clone(),
                    detail: Some(format!(
                        "workspaceCode={}, sessionCode={}, agent={}, recoveryAttempts={}/{}, error={}",
                        task.workspace_code.as_deref().unwrap_or(""),
                        session_code,
                        task.agent_code,
                        rec.attempt_count,
                        SESSION_RECOVERY_MAX_ATTEMPTS,
                        rec.last_error.as_deref().unwrap_or("")
                    )),
                    updated_at: Some(format!(
                        "{}:exhausted:{}",
                        rec.origin_failed_run_id, rec.attempt_count
                    )),
                });
            }
            EpisodeDecision::Retry {
                origin_failed_run_id,
                first_failed_at,
                next_attempt,
            } => {
                if resumed >= MAX_AUTO_RECOVERIES_PER_KIND {
                    continue;
                }
                match Box::pin(workspace_task_ops::resume_workspace_task(
                    state,
                    &context.assistant_code,
                    &context.user_code,
                    &context.locale,
                    &task.task_code,
                    None,
                    Vec::new(),
                ))
                .await
                {
                    Ok((_, recovery_run_code)) => {
                        record_recovery_attempt(
                            state,
                            context,
                            RecoveryAttemptRecord {
                                target_kind: SessionRecoveryTargetKind::WorkspaceTask,
                                target_id: &task.task_code,
                                origin_failed_run_id,
                                last_failed_run_id: last_run_code,
                                recovery_run_id: recovery_run_code,
                                attempt_count: next_attempt,
                                first_failed_at,
                                last_error: error_message,
                            },
                        );
                        report.handled_task_codes.insert(task.task_code.clone());
                        resumed += 1;
                        report.resumed_count += 1;
                    }
                    Err(error) => {
                        tracing::warn!(
                            task_code = %task.task_code,
                            %error,
                            "Heartbeat workspace task recovery failed"
                        );
                        record_recovery_attempt(
                            state,
                            context,
                            RecoveryAttemptRecord {
                                target_kind: SessionRecoveryTargetKind::WorkspaceTask,
                                target_id: &task.task_code,
                                origin_failed_run_id,
                                last_failed_run_id: last_run_code.clone(),
                                recovery_run_id: last_run_code,
                                attempt_count: next_attempt,
                                first_failed_at,
                                last_error: Some(&error),
                            },
                        );
                    }
                }
            }
        }
    }
}

async fn recover_threads(
    state: &AppState,
    context: &HeartbeatCheckContext,
    history_service: Option<&fw::HistoryService>,
    report: &mut SessionRecoveryReport,
) {
    let Ok(threads) = state
        .agent_framework
        .assistant_thread_catalog(&context.assistant_code)
        .await
    else {
        return;
    };
    let active_feedback_sessions: BTreeSet<String> = state
        .assistants
        .events(&context.assistant_code)
        .unwrap_or_default()
        .into_iter()
        .filter(|event| {
            event.source == AssistantEventSource::ThreadFeedback
                && matches!(
                    event.status,
                    AssistantEventStatus::Queued | AssistantEventStatus::Running
                )
        })
        .filter_map(|event| {
            event
                .payload
                .get("sessionCode")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
        })
        .collect();

    let mut resumed = 0usize;
    let prompt = t!(
        "agent_runtime.assistant.heartbeat.thread_recovery_prompt",
        locale = context.locale.as_str()
    )
    .into_owned();
    let sender = state.assistants.message_sender(&context.assistant_code);
    let invocation_service = state.assistant_invocation_service();

    for thread in threads {
        if thread.closed || thread.summary.status != fw::ThreadStatus::Failed {
            continue;
        }
        let thread_id = thread.summary.session_id.clone();
        if active_feedback_sessions.contains(&thread_id) {
            continue;
        }
        let history = if let Some(service) = history_service {
            service
                .read_session(
                    &thread_id,
                    fw::HistoryQuery {
                        limit: 5,
                        cursor: None,
                    },
                )
                .await
                .ok()
        } else {
            None
        };
        let last_history_run = history.as_ref().and_then(|h| h.runs.last());
        let last_run_id = thread
            .summary
            .latest_run_id
            .map(|id| id.to_string())
            .or_else(|| last_history_run.map(|run| run.id.to_string()));
        let Some(last_run_id) = last_run_id else {
            continue;
        };
        let error_message = last_history_run.and_then(|run| run.error.as_deref());
        let failed_at_ms = last_history_run
            .and_then(|run| run.finished_at_ms.or(Some(run.started_at_ms)))
            .and_then(|ms| i64::try_from(ms).ok())
            .unwrap_or(context.now_ms);

        match evaluate_episode(
            state,
            context,
            EpisodeObservation {
                target_kind: SessionRecoveryTargetKind::Thread,
                target_id: &thread_id,
                latest_failed_run_id: &last_run_id,
                failed_at_ms,
                error_code: None,
                error_message,
            },
        ) {
            EpisodeDecision::Skip => {}
            EpisodeDecision::CoolingDown => {
                report.handled_thread_ids.insert(thread_id);
            }
            EpisodeDecision::Exhausted { state: rec } => {
                report.handled_thread_ids.insert(thread_id.clone());
                report.exhausted_findings.push(HeartbeatCheckFinding {
                    kind: "thread_recovery_failed".into(),
                    id: thread_id,
                    title: thread
                        .summary
                        .title
                        .unwrap_or_else(|| thread.agent_code.clone()),
                    status: "Failed".into(),
                    detail: Some(format!(
                        "agent={}, taskCode={}, recoveryAttempts={}/{}, error={}",
                        thread.agent_code,
                        thread.task_code.as_deref().unwrap_or(""),
                        rec.attempt_count,
                        SESSION_RECOVERY_MAX_ATTEMPTS,
                        rec.last_error.as_deref().unwrap_or("")
                    )),
                    updated_at: Some(format!(
                        "{}:exhausted:{}",
                        rec.origin_failed_run_id, rec.attempt_count
                    )),
                });
            }
            EpisodeDecision::Retry {
                origin_failed_run_id,
                first_failed_at,
                next_attempt,
            } => {
                if resumed >= MAX_AUTO_RECOVERIES_PER_KIND {
                    continue;
                }
                match Box::pin(state.agent_framework.assistant_thread_recover(
                    AssistantThreadRecoveryRequest {
                        assistant: &context.assistant_code,
                        thread_id: &thread_id,
                        message: &prompt,
                        user: &context.user_code,
                        locale: &context.locale,
                        sender: sender.clone(),
                    },
                    &invocation_service,
                ))
                .await
                {
                    Ok(summary) => {
                        let recovery_run_id = summary
                            .latest_run_id
                            .map(|id| id.to_string())
                            .unwrap_or_else(|| last_run_id.clone());
                        record_recovery_attempt(
                            state,
                            context,
                            RecoveryAttemptRecord {
                                target_kind: SessionRecoveryTargetKind::Thread,
                                target_id: &thread_id,
                                origin_failed_run_id,
                                last_failed_run_id: last_run_id,
                                recovery_run_id,
                                attempt_count: next_attempt,
                                first_failed_at,
                                last_error: error_message,
                            },
                        );
                        report.handled_thread_ids.insert(thread_id);
                        resumed += 1;
                        report.resumed_count += 1;
                    }
                    Err(error) => {
                        let err_str = error.to_string();
                        tracing::warn!(
                            thread_id,
                            %err_str,
                            "Heartbeat collaboration thread recovery failed"
                        );
                        record_recovery_attempt(
                            state,
                            context,
                            RecoveryAttemptRecord {
                                target_kind: SessionRecoveryTargetKind::Thread,
                                target_id: &thread_id,
                                origin_failed_run_id,
                                last_failed_run_id: last_run_id.clone(),
                                recovery_run_id: last_run_id,
                                attempt_count: next_attempt,
                                first_failed_at,
                                last_error: Some(&err_str),
                            },
                        );
                    }
                }
            }
        }
    }
}

async fn recover_assistant_events(
    state: &AppState,
    context: &HeartbeatCheckContext,
    history_service: Option<&fw::HistoryService>,
    report: &mut SessionRecoveryReport,
) {
    let Ok(events) = state.assistants.events(&context.assistant_code) else {
        return;
    };
    let mut latest_by_session = std::collections::BTreeMap::<String, AssistantEvent>::new();
    for event in events {
        if !matches!(
            event.source,
            AssistantEventSource::UserMessage
                | AssistantEventSource::TaskReminder
                | AssistantEventSource::ThreadFeedback
        ) {
            continue;
        }
        let Some(session_code) = event.session_code.clone() else {
            continue;
        };
        // `events()` is ordered newest-first; keep only the latest event per session.
        latest_by_session.entry(session_code).or_insert(event);
    }

    let mut resumed = 0usize;
    let recovery_prompt = t!(
        "agent_runtime.assistant.heartbeat.assistant_session_recovery_prompt",
        locale = context.locale.as_str()
    )
    .into_owned();

    for (session_code, event) in latest_by_session {
        if event.status != AssistantEventStatus::Failed {
            continue;
        }
        if state
            .active_runs
            .snapshot(&session_code)
            .ok()
            .flatten()
            .is_some()
        {
            continue;
        }
        let history = if let Some(service) = history_service {
            service
                .read_session(
                    &session_code,
                    fw::HistoryQuery {
                        limit: 5,
                        cursor: None,
                    },
                )
                .await
                .ok()
        } else {
            None
        };
        let last_history_run = history.as_ref().and_then(|h| h.runs.last());
        let agent_run = state.agent_runs.get_run(&event.event_id).ok();
        let error_code = agent_run
            .as_ref()
            .and_then(|record| record.error_code.as_deref());
        let error_message = event
            .result
            .as_deref()
            .or_else(|| last_history_run.and_then(|run| run.error.as_deref()))
            .or_else(|| {
                agent_run
                    .as_ref()
                    .and_then(|record| record.error_message.as_deref())
            });
        let failed_at_ms = last_history_run
            .and_then(|run| run.finished_at_ms.or(Some(run.started_at_ms)))
            .and_then(|ms| i64::try_from(ms).ok())
            .unwrap_or(event.available_at.max(event.created_at));

        match evaluate_episode(
            state,
            context,
            EpisodeObservation {
                target_kind: SessionRecoveryTargetKind::AssistantEvent,
                target_id: &session_code,
                latest_failed_run_id: &event.event_id,
                failed_at_ms,
                error_code,
                error_message,
            },
        ) {
            EpisodeDecision::Skip | EpisodeDecision::CoolingDown => {}
            EpisodeDecision::Exhausted { state: rec } => {
                report.exhausted_findings.push(HeartbeatCheckFinding {
                    kind: "assistant_session_recovery_failed".into(),
                    id: session_code.clone(),
                    title: format!("{:?}", event.source),
                    status: "Failed".into(),
                    detail: Some(format!(
                        "sessionCode={}, eventId={}, recoveryAttempts={}/{}, error={}",
                        session_code,
                        event.event_id,
                        rec.attempt_count,
                        SESSION_RECOVERY_MAX_ATTEMPTS,
                        rec.last_error.as_deref().unwrap_or("")
                    )),
                    updated_at: Some(format!(
                        "{}:exhausted:{}",
                        rec.origin_failed_run_id, rec.attempt_count
                    )),
                });
            }
            EpisodeDecision::Retry {
                origin_failed_run_id,
                first_failed_at,
                next_attempt,
            } => {
                if resumed >= MAX_AUTO_RECOVERIES_PER_KIND {
                    continue;
                }
                let mut payload = event.payload.clone();
                if !payload.is_object() {
                    payload = serde_json::json!({});
                }
                let user_msg_already_persisted = event.source == AssistantEventSource::UserMessage
                    && history.as_ref().is_some_and(|h| {
                        h.records
                            .messages
                            .iter()
                            .any(|msg| msg.run_id.to_string() == event.event_id)
                    });
                if user_msg_already_persisted
                    && let Some(map) = payload.as_object_mut()
                {
                    map.insert("content".into(), serde_json::Value::String(recovery_prompt.clone()));
                    map.insert(
                        "recoverySenderAssistantCode".into(),
                        serde_json::Value::String(context.assistant_code.clone()),
                    );
                }
                if let Some(map) = payload.as_object_mut() {
                    map.entry("locale")
                        .or_insert_with(|| serde_json::Value::String(context.locale.clone()));
                }
                let dedup_key = format!("recovery:{}:attempt-{}", origin_failed_run_id, next_attempt);
                match state.assistants.publish_event(AssistantEventInput {
                    assistant_code: context.assistant_code.clone(),
                    source: event.source,
                    dedup_key,
                    session_code: Some(session_code.clone()),
                    task_code: event.task_code.clone(),
                    workspace_code: event.workspace_code.clone(),
                    payload,
                    available_at: context.now_ms,
                }) {
                    Ok(queued) => {
                        record_recovery_attempt(
                            state,
                            context,
                            RecoveryAttemptRecord {
                                target_kind: SessionRecoveryTargetKind::AssistantEvent,
                                target_id: &session_code,
                                origin_failed_run_id,
                                last_failed_run_id: event.event_id,
                                recovery_run_id: queued.event_id,
                                attempt_count: next_attempt,
                                first_failed_at,
                                last_error: error_message,
                            },
                        );
                        resumed += 1;
                        report.resumed_count += 1;
                    }
                    Err(error) => {
                        tracing::warn!(
                            session_code,
                            %error,
                            "Heartbeat assistant event recovery failed to enqueue"
                        );
                    }
                }
            }
        }
    }
}

fn parse_rfc3339_ms(raw: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(max_chars).collect();
    out.push('…');
    out
}
