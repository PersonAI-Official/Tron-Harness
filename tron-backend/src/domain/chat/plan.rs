use serde::{Deserialize, Serialize};

use super::ChatArtifactItem;

/// Persisted lifecycle of a session plan. A new save always returns to `Draft`;
/// approval binds the exact revision the user confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SessionPlanStatus {
    Draft,
    Approved,
    Superseded,
}

/// Public metadata of the one plan owned by a chat session. The Markdown body
/// lives next to the session working directory at `.tron/plan.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPlanMetadata {
    pub plan_id: String,
    pub session_code: String,
    pub title: String,
    pub summary: Option<String>,
    pub status: SessionPlanStatus,
    pub revision: i64,
    pub relative_path: String,
    pub content_sha256: String,
    pub byte_size: u64,
    pub last_run_code: Option<String>,
    pub approved_revision: Option<i64>,
    pub approved_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Metadata and Markdown body of a persisted session plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPlanDocument {
    pub metadata: SessionPlanMetadata,
    pub content: String,
}

/// Validated input for creating or replacing the plan owned by a session.
#[derive(Debug, Clone, Default)]
pub struct SaveSessionPlanInput {
    pub title: String,
    pub summary: Option<String>,
    pub content: String,
    pub run_code: Option<String>,
}

/// Public projection of one delivered file attached to a session run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionArtifactEntry {
    pub run_code: String,
    pub item: ChatArtifactItem,
}

/// Run-local snapshot of the persisted plan handed to the context contributor.
/// It is loaded by the host before the run starts and is never serialized.
#[derive(Debug, Clone)]
pub struct SessionPlanContextData {
    pub metadata: SessionPlanMetadata,
    pub content: String,
}
