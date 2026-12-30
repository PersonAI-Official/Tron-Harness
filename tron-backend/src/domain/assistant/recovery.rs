//! Domain models and retry policy for PersonAI heartbeat session recovery.
use serde::{Deserialize, Serialize};

pub const SESSION_RECOVERY_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;
pub const SESSION_RECOVERY_MAX_ATTEMPTS: u32 = 3;
pub const SESSION_RECOVERY_PRUNE_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SessionRecoveryTargetKind {
    ChatSession,
    WorkspaceTask,
    Thread,
    AssistantEvent,
}

impl SessionRecoveryTargetKind {
    pub fn as_storage_str(self) -> &'static str {
        match self {
            Self::ChatSession => "ChatSession",
            Self::WorkspaceTask => "WorkspaceTask",
            Self::Thread => "Thread",
            Self::AssistantEvent => "AssistantEvent",
        }
    }

    pub fn from_storage_str(raw: &str) -> Option<Self> {
        match raw {
            "ChatSession" => Some(Self::ChatSession),
            "WorkspaceTask" => Some(Self::WorkspaceTask),
            "Thread" => Some(Self::Thread),
            "AssistantEvent" => Some(Self::AssistantEvent),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRecoveryState {
    pub target_kind: SessionRecoveryTargetKind,
    pub target_id: String,
    pub assistant_code: String,
    pub origin_failed_run_id: String,
    pub last_failed_run_id: String,
    pub last_recovery_run_id: Option<String>,
    pub attempt_count: u32,
    pub first_failed_at: i64,
    pub last_attempt_at: Option<i64>,
    pub next_retry_at: Option<i64>,
    pub last_error: Option<String>,
    pub exhausted_at: Option<i64>,
    pub updated_at: i64,
}

/// Simple bounded backoff between automatic recovery attempts for one failure episode.
pub fn recovery_backoff_ms(attempt_count: u32) -> i64 {
    match attempt_count {
        0 => 0,
        1 => 5 * 60 * 1000,
        _ => 15 * 60 * 1000,
    }
}

/// Exclude only terminal hard errors where retrying the same session cannot help.
/// Everything else (quota/credits exhaustion, 402/429, disconnects, timeouts, 5xx,
/// orphaned runs, etc.) is eligible for automatic heartbeat retry.
pub fn is_non_retryable_failure(error_code: Option<&str>, error_message: Option<&str>) -> bool {
    let code = error_code.unwrap_or("").to_ascii_lowercase();
    let msg = error_message.unwrap_or("").to_ascii_lowercase();
    let combined = if code.is_empty() {
        msg.as_str()
    } else if msg.is_empty() {
        code.as_str()
    } else {
        // Check each separately below to avoid allocating.
        ""
    };

    const NON_RETRYABLE_PATTERNS: &[&str] = &[
        "cancelled",
        "canceled",
        "stopped",
        "http 401",
        "http 403",
        "status 401",
        "status 403",
        "device_unbound",
        "设备已解绑",
        "authentication",
        "unauthorized",
        "invalid_api_key",
        "invalid api key",
        "decrypt failed",
        "decrypt_error",
        "context_length_exceeded",
        "context_window_exceeded",
        "context overflow",
        "context_overflow",
        "payload_too_large",
        "request_too_large",
        "http 413",
        "step_limit",
        "tool_call_limit",
        "max_steps_exceeded",
        "max_tool_calls_exceeded",
        "model_not_found",
        "invalid_request",
    ];

    if !combined.is_empty() {
        return NON_RETRYABLE_PATTERNS
            .iter()
            .any(|pattern| combined.contains(pattern));
    }

    NON_RETRYABLE_PATTERNS
        .iter()
        .any(|pattern| code.contains(pattern) || msg.contains(pattern))
}
