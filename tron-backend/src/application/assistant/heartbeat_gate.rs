//! Extensible pre-check pipeline that gates PersonAI heartbeat wakeups.
//!
//! Built-in platform checks and future user-defined check scripts share this
//! same `HeartbeatChecker` contract, state persistence, trigger fingerprint
//! deduplication, and deduplicated error notification lifecycle.

use super::{AssistantService, NotificationInput};
use crate::domain::assistant::{
    AssistantError, AssistantHeartbeatCheckState, HeartbeatCheckFinding, HeartbeatCheckOutcome,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{sync::Arc, time::Instant};
use tron_i18n::t;

#[derive(Debug, Clone)]
pub struct HeartbeatCheckContext {
    pub assistant_code: String,
    pub is_main: bool,
    pub user_code: String,
    pub locale: String,
    pub now_ms: i64,
}

#[derive(Debug, Clone)]
pub enum HeartbeatCheckExecution {
    Idle {
        summary: Option<String>,
    },
    Triggered {
        summary: String,
        fingerprint: String,
        findings: Vec<HeartbeatCheckFinding>,
    },
    Error {
        error_fingerprint: String,
        message: String,
    },
}

#[derive(Debug, Clone)]
pub struct HeartbeatFingerprintCommit {
    pub check_id: String,
    pub fingerprint: String,
    pub checked_at: i64,
}

#[async_trait::async_trait]
pub trait HeartbeatChecker: Send + Sync {
    fn check_id(&self) -> &str;
    fn display_name(&self, locale: &str) -> String;
    async fn run(&self, context: &HeartbeatCheckContext) -> HeartbeatCheckExecution;
}

#[derive(Debug, Clone)]
pub enum HeartbeatGateOutcome {
    Skip {
        summary: String,
    },
    Trigger {
        checks_payload: Value,
        pending_commits: Vec<HeartbeatFingerprintCommit>,
    },
    Fail {
        reason: String,
    },
}

pub struct HeartbeatGatePipeline {
    assistants: AssistantService,
    checkers: Vec<Arc<dyn HeartbeatChecker>>,
}

impl HeartbeatGatePipeline {
    pub fn new(assistants: AssistantService, checkers: Vec<Arc<dyn HeartbeatChecker>>) -> Self {
        Self {
            assistants,
            checkers,
        }
    }

    pub async fn evaluate(
        &self,
        context: &HeartbeatCheckContext,
    ) -> Result<HeartbeatGateOutcome, AssistantError> {
        let locale = context.locale.as_str();
        let mut triggered_checks = Vec::new();
        let mut pending_commits = Vec::new();
        let mut custom_idle_summaries = Vec::new();
        let mut errors = Vec::new();
        let mut any_duplicate = false;

        for checker in &self.checkers {
            let check_id = checker.check_id();
            let check_name = checker.display_name(locale);
            let started = Instant::now();
            let previous = self
                .assistants
                .get_heartbeat_check_state(&context.assistant_code, check_id)?;
            let execution = checker.run(context).await;
            let duration_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);

            match execution {
                HeartbeatCheckExecution::Idle {
                    summary: custom_summary,
                } => {
                    self.resolve_previous_error_notice(previous.as_ref(), context.now_ms);
                    let summary = if let Some(custom) = custom_summary {
                        custom_idle_summaries.push(custom.clone());
                        custom
                    } else {
                        t!(
                            "agent_runtime.assistant.heartbeat.not_woken_idle",
                            locale = locale
                        )
                        .into_owned()
                    };
                    let next = AssistantHeartbeatCheckState {
                        assistant_code: context.assistant_code.clone(),
                        check_id: check_id.to_owned(),
                        last_checked_at: Some(context.now_ms),
                        last_outcome: Some(HeartbeatCheckOutcome::Idle),
                        last_duration_ms: Some(duration_ms),
                        last_summary: Some(summary),
                        last_error: None,
                        last_triggered_fingerprint: None,
                        last_error_fingerprint: None,
                        active_error_notification_id: None,
                        consecutive_failures: 0,
                        updated_at: context.now_ms,
                    };
                    self.assistants.save_heartbeat_check_state(&next)?;
                }
                HeartbeatCheckExecution::Triggered {
                    summary,
                    fingerprint,
                    findings,
                } => {
                    self.resolve_previous_error_notice(previous.as_ref(), context.now_ms);
                    let is_duplicate = previous
                        .as_ref()
                        .and_then(|state| state.last_triggered_fingerprint.as_deref())
                        == Some(fingerprint.as_str());
                    let persisted_fingerprint = if is_duplicate {
                        any_duplicate = true;
                        Some(fingerprint)
                    } else {
                        triggered_checks.push(json!({
                            "checkId": check_id,
                            "name": check_name,
                            "summary": summary,
                            "findingCount": findings.len(),
                            "findings": findings,
                        }));
                        pending_commits.push(HeartbeatFingerprintCommit {
                            check_id: check_id.to_owned(),
                            fingerprint,
                            checked_at: context.now_ms,
                        });
                        // Defer persisting the new fingerprint until the wakeup event
                        // finishes successfully so a failed heartbeat never swallows retries.
                        previous
                            .as_ref()
                            .and_then(|state| state.last_triggered_fingerprint.clone())
                    };
                    let outcome = if is_duplicate {
                        HeartbeatCheckOutcome::IdleDuplicate
                    } else {
                        HeartbeatCheckOutcome::Triggered
                    };
                    let state_summary = if is_duplicate {
                        t!(
                            "agent_runtime.assistant.heartbeat.not_woken_unchanged",
                            locale = locale
                        )
                        .into_owned()
                    } else {
                        summary
                    };
                    let next = AssistantHeartbeatCheckState {
                        assistant_code: context.assistant_code.clone(),
                        check_id: check_id.to_owned(),
                        last_checked_at: Some(context.now_ms),
                        last_outcome: Some(outcome),
                        last_duration_ms: Some(duration_ms),
                        last_summary: Some(state_summary),
                        last_error: None,
                        last_triggered_fingerprint: persisted_fingerprint,
                        last_error_fingerprint: None,
                        active_error_notification_id: None,
                        consecutive_failures: 0,
                        updated_at: context.now_ms,
                    };
                    self.assistants.save_heartbeat_check_state(&next)?;
                }
                HeartbeatCheckExecution::Error {
                    error_fingerprint,
                    message,
                } => {
                    let previous_failures = previous
                        .as_ref()
                        .map(|state| state.consecutive_failures)
                        .unwrap_or(0);
                    let same_error = previous
                        .as_ref()
                        .and_then(|state| state.last_error_fingerprint.as_deref())
                        == Some(error_fingerprint.as_str());
                    let notification_id = if same_error {
                        previous
                            .as_ref()
                            .and_then(|state| state.active_error_notification_id.clone())
                    } else {
                        // Resolve any previous distinct error notice before issuing the new incident notice.
                        self.resolve_previous_error_notice(previous.as_ref(), context.now_ms);
                        self.notify_check_error(
                            context,
                            check_id,
                            &check_name,
                            &error_fingerprint,
                            &message,
                        )
                    };
                    let next = AssistantHeartbeatCheckState {
                        assistant_code: context.assistant_code.clone(),
                        check_id: check_id.to_owned(),
                        last_checked_at: Some(context.now_ms),
                        last_outcome: Some(HeartbeatCheckOutcome::Error),
                        last_duration_ms: Some(duration_ms),
                        last_summary: None,
                        last_error: Some(message.clone()),
                        last_triggered_fingerprint: previous
                            .as_ref()
                            .and_then(|state| state.last_triggered_fingerprint.clone()),
                        last_error_fingerprint: Some(error_fingerprint),
                        active_error_notification_id: notification_id,
                        consecutive_failures: previous_failures.saturating_add(1),
                        updated_at: context.now_ms,
                    };
                    self.assistants.save_heartbeat_check_state(&next)?;
                    errors.push(format!("{check_name}: {message}"));
                }
            }
        }

        if !errors.is_empty() && triggered_checks.is_empty() {
            let reason = t!(
                "agent_runtime.assistant.heartbeat.check_failed",
                locale = locale,
                reason = errors.join("; ")
            );
            return Ok(HeartbeatGateOutcome::Fail { reason });
        }

        if triggered_checks.is_empty() {
            let summary = if !custom_idle_summaries.is_empty() {
                custom_idle_summaries.join("; ")
            } else if any_duplicate {
                t!(
                    "agent_runtime.assistant.heartbeat.not_woken_unchanged",
                    locale = locale
                )
                .into_owned()
            } else {
                t!(
                    "agent_runtime.assistant.heartbeat.not_woken_idle",
                    locale = locale
                )
                .into_owned()
            };
            return Ok(HeartbeatGateOutcome::Skip { summary });
        }

        Ok(HeartbeatGateOutcome::Trigger {
            checks_payload: Value::Array(triggered_checks),
            pending_commits,
        })
    }

    /// Commit deferred trigger fingerprints after the wakeup event succeeds.
    /// Guarded by `last_checked_at` so a stale completion never overwrites a newer check.
    pub fn commit_triggered_fingerprints(
        assistants: &AssistantService,
        assistant_code: &str,
        commits: &[HeartbeatFingerprintCommit],
        now_ms: i64,
    ) {
        for commit in commits {
            let Ok(Some(mut state)) =
                assistants.get_heartbeat_check_state(assistant_code, &commit.check_id)
            else {
                continue;
            };
            if state.last_checked_at != Some(commit.checked_at) {
                continue;
            }
            state.last_triggered_fingerprint = Some(commit.fingerprint.clone());
            state.updated_at = now_ms;
            if let Err(error) = assistants.save_heartbeat_check_state(&state) {
                tracing::warn!(
                    assistant_code,
                    check_id = %commit.check_id,
                    %error,
                    "Failed to commit heartbeat trigger fingerprint"
                );
            }
        }
    }

    fn resolve_previous_error_notice(
        &self,
        previous: Option<&AssistantHeartbeatCheckState>,
        now_ms: i64,
    ) {
        if let Some(notice_id) = previous.and_then(|s| s.active_error_notification_id.as_deref())
            && let Err(error) = self.assistants.resolve_notification(notice_id, now_ms) {
                tracing::warn!(
                    notification_id = %notice_id,
                    %error,
                    "Failed to resolve previous heartbeat check error notification"
                );
            }
    }

    fn notify_check_error(
        &self,
        context: &HeartbeatCheckContext,
        check_id: &str,
        check_name: &str,
        error_fingerprint: &str,
        reason: &str,
    ) -> Option<String> {
        let locale = context.locale.as_str();
        let assistant_name = self
            .assistants
            .soul(&context.assistant_code)
            .map(|soul| soul.name)
            .unwrap_or_else(|_| context.assistant_code.clone());
        let title = t!(
            "agent_runtime.assistant.heartbeat.check_failed_notice_title",
            locale = locale,
            assistant = assistant_name.as_str()
        );
        let body = t!(
            "agent_runtime.assistant.heartbeat.check_failed_notice_body",
            locale = locale,
            check = check_name,
            reason = reason
        );
        let dedup_key = format!(
            "heartbeat-check-error:{}:{}:{}:{}",
            context.assistant_code,
            check_id,
            &error_fingerprint[..error_fingerprint.len().min(16)],
            context.now_ms
        );
        let href = format!("/assistants?assistant={}&tab=work", context.assistant_code);
        match self.assistants.notify(NotificationInput {
            dedup_key,
            assistant_code: Some(context.assistant_code.clone()),
            title,
            body,
            category: "HeartbeatCheckError".into(),
            target: json!({
                "assistantCode": context.assistant_code,
                "checkId": check_id,
                "href": href,
            }),
        }) {
            Ok(notice) => Some(notice.id),
            Err(error) => {
                tracing::error!(
                    assistant_code = %context.assistant_code,
                    check_id = %check_id,
                    %error,
                    "Failed to publish heartbeat check error notification"
                );
                None
            }
        }
    }
}

pub fn fingerprint_text(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}
