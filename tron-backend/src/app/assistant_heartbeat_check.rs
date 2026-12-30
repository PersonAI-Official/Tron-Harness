//! Built-in deterministic Tron Harness platform data checker for PersonAI heartbeats.
//!
//! Runs in-process against Tron's application services before any LLM session is
//! created, avoiding idle token spend while passing concrete findings straight
//! into `assistant_wakeup` when work actually requires attention.

use crate::{
    app::{AppState, assistant_session_recovery},
    application::assistant::heartbeat_gate::{
        HeartbeatCheckContext, HeartbeatCheckExecution, HeartbeatChecker, fingerprint_text,
    },
    domain::{
        assistant::{
            AssistantEventSource, AssistantEventStatus, BUILTIN_PLATFORM_CHECK_ID,
            HeartbeatCheckFinding,
        },
        assistant_memory::SkillCandidateStatus,
        automation::{AutomationExecutionStatus, AutomationListQuery, AutomationStatus},
        task::{CLOSED_STATUS_CODE, NOT_STARTED_STATUS_CODE, TaskExecutionStatus},
        workspace::{WorkspaceListQuery, WorkspaceStatus},
    },
};
use eliteforge_agent_core as fw;
use std::collections::BTreeSet;
use tron_i18n::t;

const MAX_FINDINGS_PER_CATEGORY: usize = 20;
const MAX_DETAIL_CHARS: usize = 300;

pub(super) struct BuiltinTronPlatformChecker {
    state: AppState,
}

impl BuiltinTronPlatformChecker {
    pub(super) fn new(state: AppState) -> Self {
        Self { state }
    }

    async fn collect_findings(
        &self,
        context: &HeartbeatCheckContext,
    ) -> Result<(Vec<HeartbeatCheckFinding>, usize), String> {
        let recovery_report =
            assistant_session_recovery::run_recovery_pass(&self.state, context).await;
        let mut findings = Vec::new();
        let pending_changes = self
            .state
            .assistants
            .pending_work_changes(&context.assistant_code)
            .map_err(|error| format!("work_changes: {error}"))?;

        // 1. Open PersonAI tasks needing attention (overdue, unscheduled, or ready to close).
        self.collect_task_findings(context, &pending_changes, &mut findings)?;

        // 2. Unclosed collaboration threads needing follow-up (excluding running / queued feedback).
        self.collect_thread_findings(
            context,
            &pending_changes,
            &recovery_report.handled_thread_ids,
            &mut findings,
        )
        .await?;

        // 3. Unnotified unresolved NeedsDecision / Blocked work changes.
        self.collect_unnotified_work_changes(&pending_changes, &mut findings);

        // 4. Latest failed active automations across all active workspaces.
        self.collect_failed_automations(&mut findings)?;

        // 5. Failed skill candidates (validation or install failures).
        self.collect_failed_skill_candidates(context, &mut findings)?;

        // 6. Incomplete workspace tasks across all active workspaces (not-started to execute; started sessions to track/recover).
        self.collect_workspace_task_findings(&recovery_report.handled_task_codes, &mut findings)
            .await?;

        // 7. Sessions whose automatic heartbeat recovery budget is exhausted.
        findings.extend(recovery_report.exhausted_findings);

        findings.sort_by(|left, right| {
            left.kind
                .cmp(&right.kind)
                .then_with(|| left.id.cmp(&right.id))
        });
        Ok((findings, recovery_report.resumed_count))
    }

    fn collect_task_findings(
        &self,
        context: &HeartbeatCheckContext,
        pending_changes: &[crate::domain::assistant::AssistantWorkChange],
        findings: &mut Vec<HeartbeatCheckFinding>,
    ) -> Result<(), String> {
        let open_tasks = self
            .state
            .tasks
            .open_assistant_tasks(&context.assistant_code)
            .map_err(|error| format!("tasks: {error:?}"))?;
        let blocked_tasks: BTreeSet<&str> = pending_changes
            .iter()
            .filter(|change| change.resolved_at.is_none() && change.kind.actionable())
            .map(|change| change.task_code.as_str())
            .collect();
        let mut count = 0usize;
        for task in open_tasks {
            if count >= MAX_FINDINGS_PER_CATEGORY {
                break;
            }
            let overdue = task.due_at.is_some_and(|due| due <= context.now_ms);
            let unscheduled = task.next_followup_at.is_none();
            let ready_to_close = !task.subtasks.is_empty()
                && task
                    .subtasks
                    .iter()
                    .all(|subtask| subtask.status == CLOSED_STATUS_CODE)
                && task
                    .execution_result
                    .as_deref()
                    .is_some_and(|result| !result.trim().is_empty())
                && !blocked_tasks.contains(task.task_code.as_str());
            if !overdue && !unscheduled && !ready_to_close {
                continue;
            }
            let mut reasons = Vec::new();
            if overdue {
                reasons.push("overdue");
            }
            if unscheduled {
                reasons.push("missing_followup_schedule");
            }
            if ready_to_close {
                reasons.push("all_subtasks_closed_pending_closure");
            }
            findings.push(HeartbeatCheckFinding {
                kind: "assistant_task".into(),
                id: task.task_code,
                title: task.title,
                status: task.status,
                detail: Some(format!("reasons={}", reasons.join(","))),
                updated_at: Some(task.updated_at),
            });
            count += 1;
        }
        Ok(())
    }

    async fn collect_thread_findings(
        &self,
        context: &HeartbeatCheckContext,
        pending_changes: &[crate::domain::assistant::AssistantWorkChange],
        handled_thread_ids: &BTreeSet<String>,
        findings: &mut Vec<HeartbeatCheckFinding>,
    ) -> Result<(), String> {
        let threads = self
            .state
            .agent_framework
            .assistant_thread_catalog(&context.assistant_code)
            .await
            .map_err(|error| format!("collaboration_threads: {error}"))?;
        let active_feedback_sessions: BTreeSet<String> = self
            .state
            .assistants
            .events(&context.assistant_code)
            .map_err(|error| format!("assistant_events: {error}"))?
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

        let mut count = 0usize;
        for thread in threads {
            if count >= MAX_FINDINGS_PER_CATEGORY || thread.closed {
                continue;
            }
            if handled_thread_ids.contains(&thread.summary.session_id) {
                continue;
            }
            if thread.summary.status == fw::ThreadStatus::Running {
                continue;
            }
            if active_feedback_sessions.contains(&thread.summary.session_id) {
                continue;
            }
            let status_label = format!("{:?}", thread.summary.status);
            match thread.summary.status {
                fw::ThreadStatus::AwaitingInput => {
                    let already_notified = pending_changes.iter().any(|change| {
                        change.resolved_at.is_none()
                            && change.kind.actionable()
                            && change.notification.is_some()
                            && (change
                                .evidence
                                .iter()
                                .any(|item| item.contains(&thread.summary.session_id))
                                || thread
                                    .task_code
                                    .as_deref()
                                    .is_some_and(|code| code == change.task_code))
                    });
                    if already_notified {
                        continue;
                    }
                    findings.push(HeartbeatCheckFinding {
                        kind: "thread_awaiting_input".into(),
                        id: thread.summary.session_id,
                        title: thread
                            .summary
                            .title
                            .unwrap_or_else(|| thread.agent_code.clone()),
                        status: status_label,
                        detail: thread
                            .task_code
                            .map(|code| format!("agent={}, taskCode={code}", thread.agent_code))
                            .or_else(|| Some(format!("agent={}", thread.agent_code))),
                        updated_at: thread
                            .summary
                            .latest_run_id
                            .map(|run_id| run_id.to_string()),
                    });
                    count += 1;
                }
                fw::ThreadStatus::Completed
                | fw::ThreadStatus::Failed
                | fw::ThreadStatus::Cancelled => {
                    findings.push(HeartbeatCheckFinding {
                        kind: "thread_unclosed".into(),
                        id: thread.summary.session_id,
                        title: thread
                            .summary
                            .title
                            .unwrap_or_else(|| thread.agent_code.clone()),
                        status: status_label,
                        detail: thread
                            .task_code
                            .map(|code| format!("agent={}, taskCode={code}", thread.agent_code))
                            .or_else(|| Some(format!("agent={}", thread.agent_code))),
                        updated_at: thread
                            .summary
                            .latest_run_id
                            .map(|run_id| run_id.to_string()),
                    });
                    count += 1;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn collect_unnotified_work_changes(
        &self,
        pending_changes: &[crate::domain::assistant::AssistantWorkChange],
        findings: &mut Vec<HeartbeatCheckFinding>,
    ) {
        let mut count = 0usize;
        for change in pending_changes {
            if count >= MAX_FINDINGS_PER_CATEGORY {
                break;
            }
            if !change.kind.actionable()
                || change.resolved_at.is_some()
                || change.notification.is_some()
            {
                continue;
            }
            findings.push(HeartbeatCheckFinding {
                kind: "unnotified_work_change".into(),
                id: change.change_id.clone(),
                title: truncate_chars(&change.summary, 120),
                status: format!("{:?}", change.kind),
                detail: Some(format!(
                    "taskCode={}, changeKey={}",
                    change.task_code, change.change_key
                )),
                updated_at: Some(change.created_at.to_string()),
            });
            count += 1;
        }
    }

    fn active_workspace_codes(&self) -> Result<Vec<String>, String> {
        self.state
            .workspaces
            .list_workspace_options(WorkspaceListQuery {
                include_archived: Some(false),
                search: None,
                status: Some(WorkspaceStatus::Active),
                root_only: None,
            })
            .map(|options| {
                options
                    .into_iter()
                    .map(|option| option.workspace_code)
                    .collect()
            })
            .map_err(|error| format!("workspaces: {error:?}"))
    }

    fn collect_failed_automations(
        &self,
        findings: &mut Vec<HeartbeatCheckFinding>,
    ) -> Result<(), String> {
        let workspaces = self.active_workspace_codes()?;
        let mut count = 0usize;
        for workspace_code in workspaces {
            if count >= MAX_FINDINGS_PER_CATEGORY {
                break;
            }
            let mut current = 1usize;
            loop {
                let page = match self
                    .state
                    .automations
                    .list_automations(AutomationListQuery {
                        workspace_code: Some(workspace_code.clone()),
                        current: Some(current),
                        size: Some(100),
                        search: None,
                        status: Some(AutomationStatus::Active),
                        include_archived: Some(false),
                    }) {
                    Ok(page) => page,
                    Err(crate::domain::automation::AutomationError::InvalidWorkspace) => break,
                    Err(error) => return Err(format!("automations({workspace_code}): {error:?}")),
                };
                for item in &page.records {
                    if count >= MAX_FINDINGS_PER_CATEGORY {
                        break;
                    }
                    if item.last_execution_status != Some(AutomationExecutionStatus::Failed) {
                        continue;
                    }
                    let summary_part = item
                        .last_execution_summary
                        .as_deref()
                        .map(|text| truncate_chars(text, MAX_DETAIL_CHARS))
                        .unwrap_or_default();
                    let detail = format!(
                        "workspaceCode={}, executionCode={}, summary={}",
                        item.workspace_code,
                        item.last_execution_code.as_deref().unwrap_or(""),
                        summary_part
                    );
                    findings.push(HeartbeatCheckFinding {
                        kind: "automation_failed".into(),
                        id: item.automation_code.clone(),
                        title: item.name.clone(),
                        status: "Failed".into(),
                        detail: Some(detail),
                        updated_at: item
                            .last_execution_code
                            .clone()
                            .or_else(|| item.last_finished_at.clone()),
                    });
                    count += 1;
                }
                if page.records.len() < 100 || current.saturating_mul(100) >= page.total {
                    break;
                }
                current += 1;
            }
        }
        Ok(())
    }

    fn collect_failed_skill_candidates(
        &self,
        context: &HeartbeatCheckContext,
        findings: &mut Vec<HeartbeatCheckFinding>,
    ) -> Result<(), String> {
        let candidates = self
            .state
            .assistant_memory
            .list_candidates(&context.user_code)
            .map_err(|error| format!("skill_candidates: {error}"))?;
        let mut count = 0usize;
        for candidate in candidates {
            if count >= MAX_FINDINGS_PER_CATEGORY {
                break;
            }
            if !context.is_main && candidate.assistant_code != context.assistant_code {
                continue;
            }
            if !matches!(
                candidate.status,
                SkillCandidateStatus::ValidationFailed | SkillCandidateStatus::InstallFailed
            ) {
                continue;
            }
            findings.push(HeartbeatCheckFinding {
                kind: "skill_candidate_failed".into(),
                id: candidate.candidate_code,
                title: candidate.skill_name,
                status: format!("{:?}", candidate.status),
                detail: candidate
                    .last_error
                    .as_deref()
                    .map(|text| truncate_chars(text, MAX_DETAIL_CHARS)),
                updated_at: Some(format!("rev:{}", candidate.revision)),
            });
            count += 1;
        }
        Ok(())
    }

    async fn collect_workspace_task_findings(
        &self,
        handled_task_codes: &BTreeSet<String>,
        findings: &mut Vec<HeartbeatCheckFinding>,
    ) -> Result<(), String> {
        let workspaces = self.active_workspace_codes()?;
        if workspaces.is_empty() {
            return Ok(());
        }
        let open_tasks = self
            .state
            .tasks
            .open_workspace_tasks(&workspaces)
            .map_err(|error| format!("workspace_tasks: {error:?}"))?;
        if open_tasks.is_empty() {
            return Ok(());
        }
        let history_service = match self.state.agent_framework.storage_framework().await {
            Ok(framework) => framework.history().ok(),
            Err(_) => None,
        };

        let mut count = 0usize;
        for task in open_tasks {
            if count >= MAX_FINDINGS_PER_CATEGORY {
                break;
            }
            if handled_task_codes.contains(&task.task_code) {
                continue;
            }
            let workspace_code = task.workspace_code.as_deref().unwrap_or("");
            let latest_execution = self
                .state
                .tasks
                .list_task_executions(&task.task_code, 1, 1)
                .map_err(|error| format!("task_executions({}): {error:?}", task.task_code))?
                .records
                .into_iter()
                .next();
            let session_code = task.work_session_code.clone().or_else(|| {
                latest_execution
                    .as_ref()
                    .and_then(|record| record.session_code.clone())
            });

            if let Some(code) = session_code.as_deref()
                && self
                    .state
                    .active_runs
                    .snapshot(code)
                    .ok()
                    .flatten()
                    .is_some()
            {
                // Task session is actively executing right now; do not disturb.
                continue;
            }

            if task.status == NOT_STARTED_STATUS_CODE {
                findings.push(HeartbeatCheckFinding {
                    kind: "workspace_task_not_started".into(),
                    id: task.task_code.clone(),
                    title: task.title,
                    status: task.status,
                    detail: Some(format!(
                        "workspaceCode={workspace_code}, priority={:?}, agent={}",
                        task.priority, task.agent_code
                    )),
                    updated_at: Some(task.updated_at),
                });
                count += 1;
                continue;
            }

            let Some(session_code) = session_code else {
                findings.push(HeartbeatCheckFinding {
                    kind: "workspace_task_unstarted_session".into(),
                    id: task.task_code.clone(),
                    title: task.title,
                    status: task.status,
                    detail: Some(format!(
                        "workspaceCode={workspace_code}, priority={:?}, agent={}, reason=no_execution_session",
                        task.priority, task.agent_code
                    )),
                    updated_at: Some(task.updated_at),
                });
                count += 1;
                continue;
            };

            let chat_session = self.state.chats.get_session(&session_code).ok();
            let last_run_status = chat_session
                .as_ref()
                .and_then(|session| session.last_run_status.as_deref());
            let history = if let Some(service) = history_service.as_ref() {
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
            let pending_interaction_ids: Vec<String> = history
                .as_ref()
                .map(|h| {
                    h.pending_interactions
                        .iter()
                        .map(|interaction| interaction.id.to_string())
                        .collect()
                })
                .unwrap_or_default();
            let has_orphaned_framework_run =
                history.as_ref().is_some_and(|h| !h.active_runs.is_empty());

            let (kind, diagnostic) = if !pending_interaction_ids.is_empty()
                || last_run_status == Some("AWAITING_USER_INPUT")
            {
                (
                    "workspace_task_awaiting_input",
                    format!("pendingInteractions={}", pending_interaction_ids.join(",")),
                )
            } else if latest_execution
                .as_ref()
                .is_some_and(|exec| exec.status == TaskExecutionStatus::Running)
                || last_run_status == Some("RUNNING")
                || has_orphaned_framework_run
            {
                (
                    "workspace_task_stalled",
                    "execution_not_active_in_memory".to_owned(),
                )
            } else if latest_execution
                .as_ref()
                .is_some_and(|exec| exec.status == TaskExecutionStatus::Failed)
                || matches!(last_run_status, Some("FAILED" | "CANCELLED"))
            {
                let summary = history
                    .as_ref()
                    .and_then(|h| h.runs.last())
                    .and_then(|run| run.error.as_deref())
                    .or_else(|| {
                        latest_execution
                            .as_ref()
                            .and_then(|exec| exec.summary.as_deref())
                    })
                    .map(|text| truncate_chars(text, 160))
                    .unwrap_or_default();
                ("workspace_task_failed", format!("summary={summary}"))
            } else {
                (
                    "workspace_task_incomplete",
                    format!("sessionRunStatus={}", last_run_status.unwrap_or("UNKNOWN")),
                )
            };

            let version_token = format!(
                "{}|{}|{}|{}|{}",
                task.updated_at,
                session_code,
                latest_execution
                    .as_ref()
                    .map(|exec| format!("{}:{:?}", exec.execution_code, exec.status))
                    .unwrap_or_default(),
                last_run_status.unwrap_or(""),
                pending_interaction_ids.join(",")
            );
            findings.push(HeartbeatCheckFinding {
                kind: kind.into(),
                id: task.task_code.clone(),
                title: task.title,
                status: task.status,
                detail: Some(format!(
                    "workspaceCode={workspace_code}, sessionCode={session_code}, agent={}, {diagnostic}",
                    task.agent_code
                )),
                updated_at: Some(version_token),
            });
            count += 1;
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl HeartbeatChecker for BuiltinTronPlatformChecker {
    fn check_id(&self) -> &str {
        BUILTIN_PLATFORM_CHECK_ID
    }

    fn display_name(&self, locale: &str) -> String {
        t!(
            "agent_runtime.assistant.heartbeat.builtin_platform_check_name",
            locale = locale
        )
        .into_owned()
    }

    async fn run(&self, context: &HeartbeatCheckContext) -> HeartbeatCheckExecution {
        match self.collect_findings(context).await {
            Ok((findings, resumed_count)) if findings.is_empty() => {
                let summary = (resumed_count > 0).then(|| {
                    t!(
                        "agent_runtime.assistant.heartbeat.auto_resumed_summary",
                        locale = context.locale.as_str(),
                        count = resumed_count
                    )
                });
                HeartbeatCheckExecution::Idle { summary }
            }
            Ok((findings, _resumed_count)) => {
                let fingerprint_basis = findings
                    .iter()
                    .map(|item| {
                        format!(
                            "{}|{}|{}|{}",
                            item.kind,
                            item.id,
                            item.status,
                            item.updated_at.as_deref().unwrap_or("")
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let fingerprint = fingerprint_text(&fingerprint_basis);
                let summary = t!(
                    "agent_runtime.assistant.heartbeat.builtin_platform_check_triggered",
                    locale = context.locale.as_str(),
                    count = findings.len()
                );
                HeartbeatCheckExecution::Triggered {
                    summary,
                    fingerprint,
                    findings,
                }
            }
            Err(message) => {
                let error_fingerprint = fingerprint_text(&message);
                HeartbeatCheckExecution::Error {
                    error_fingerprint,
                    message,
                }
            }
        }
    }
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
