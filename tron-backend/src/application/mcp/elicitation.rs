//! In-flight MCP elicitation pending table.
//!
//! A remote MCP server may issue `elicitation/create` while a `tools/call` is
//! still open. The MCP client handler waits on a [`tokio::sync::oneshot`]
//! receiver from this hub; the chat HTTP adapter answers it with the user's
//! accept/decline/cancel decision. Entries are keyed by the owning chat
//! session so a reconnect can list what is still pending.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::application::agent::invocation::agui_warning::{
    McpRuntimeEventContext, publish_mcp_runtime_event,
};
use crate::shared::event_bus::EventBusHandle;

const CLOSED_RETENTION_MS: i64 = 60 * 60 * 1000;
const MAX_CLOSED_ENTRIES: usize = 1024;

/// Reason a pending elicitation left the active table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpElicitationCloseReason {
    Answered,
    Expired,
    Cancelled,
}

impl McpElicitationCloseReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::Expired => "expired",
            Self::Cancelled => "cancelled",
        }
    }
}

/// Event publishing context retained with a pending elicitation so any close
/// path (answer, TTL expiry, run cancellation, client drop) can notify clients
/// with `tron.mcp.elicitation_resolved`.
#[derive(Clone)]
pub struct McpElicitationEventPublisher {
    event_bus: EventBusHandle,
    workspace_code: String,
    user_code: Option<String>,
}

impl std::fmt::Debug for McpElicitationEventPublisher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpElicitationEventPublisher")
            .field("workspace_code", &self.workspace_code)
            .field("user_code", &self.user_code)
            .finish()
    }
}

impl McpElicitationEventPublisher {
    pub fn new(
        event_bus: EventBusHandle,
        workspace_code: String,
        user_code: Option<String>,
    ) -> Self {
        Self {
            event_bus,
            workspace_code,
            user_code,
        }
    }

    fn publish_resolved(&self, view: &McpPendingElicitationView, reason: McpElicitationCloseReason) {
        let value = json!({
            "elicitationId": view.elicitation_id,
            "runCode": view.run_code,
            "sessionCode": view.session_code,
            "serverCode": view.server_code,
            "reason": reason.as_str(),
        });
        publish_mcp_runtime_event(
            &self.event_bus,
            &McpRuntimeEventContext {
                run_code: &view.run_code,
                conversation_code: view.session_code.as_deref(),
                workspace_code: &self.workspace_code,
                user_code: self.user_code.as_deref(),
            },
            "agent.mcp.elicitation_resolved",
            "MCP elicitation resolved",
            value,
        );
    }
}

/// Elicitation request mode as rendered by the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpElicitationRequestMode {
    Form,
    Url,
}

/// User answer delivered to a waiting MCP client handler.
#[derive(Debug, Clone, PartialEq)]
pub enum McpElicitationDecision {
    Accept(Value),
    Decline,
    Cancel,
}

/// Public description of one pending elicitation. This is the `value` payload
/// of `tron.mcp.elicitation_requested` and the element of the pending list API.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpPendingElicitationView {
    pub elicitation_id: String,
    pub run_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_code: Option<String>,
    pub server_code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
    pub provider_id: String,
    pub account_kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    pub message: String,
    pub mode: McpElicitationRequestMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_schema: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Unix epoch milliseconds.
    pub expires_at: i64,
}

/// Registration input for one in-flight elicitation.
#[derive(Debug, Clone)]
pub struct McpPendingElicitation {
    pub run_code: String,
    pub session_code: Option<String>,
    pub server_code: String,
    pub server_name: Option<String>,
    pub provider_id: String,
    pub account_kind: String,
    pub tool_name: Option<String>,
    pub message: String,
    pub mode: McpElicitationRequestMode,
    pub requested_schema: Option<Value>,
    pub url: Option<String>,
    pub origin: Option<String>,
    /// Lifetime in seconds; bounded by the caller.
    pub ttl_seconds: u64,
    /// Optional event publisher used to emit `agent.mcp.elicitation_resolved`.
    pub event_publisher: Option<McpElicitationEventPublisher>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpElicitationRespondError {
    NotFound,
    SessionMismatch,
    Expired,
    Cancelled,
    AlreadyAnswered,
}

struct PendingEntry {
    view: McpPendingElicitationView,
    responder: Option<oneshot::Sender<McpElicitationDecision>>,
    event_publisher: Option<McpElicitationEventPublisher>,
}

struct ClosedEntry {
    session_code: Option<String>,
    run_code: String,
    reason: McpElicitationCloseReason,
    closed_at: i64,
}

#[derive(Default)]
struct HubState {
    pending: HashMap<String, PendingEntry>,
    closed: HashMap<String, ClosedEntry>,
}

struct ResolvedNotice {
    view: McpPendingElicitationView,
    reason: McpElicitationCloseReason,
    publisher: Option<McpElicitationEventPublisher>,
}

impl ResolvedNotice {
    fn publish(self) {
        if let Some(publisher) = self.publisher {
            publisher.publish_resolved(&self.view, self.reason);
        }
    }
}

/// Pending elicitation table shared by the run-time client handler and the
/// chat HTTP adapter.
#[derive(Clone, Default)]
pub struct McpElicitationHub {
    state: Arc<Mutex<HubState>>,
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(i64::MAX as u64)) as i64
}

fn new_elicitation_id() -> String {
    let random = rand::random::<u64>();
    format!("mcp-elicit-{random:016x}")
}

fn prune_closed(closed: &mut HashMap<String, ClosedEntry>, now: i64) {
    closed.retain(|_, entry| now.saturating_sub(entry.closed_at) <= CLOSED_RETENTION_MS);
    if closed.len() <= MAX_CLOSED_ENTRIES {
        return;
    }
    let overflow = closed.len() - MAX_CLOSED_ENTRIES;
    let mut oldest: Vec<(String, i64)> = closed
        .iter()
        .map(|(id, entry)| (id.clone(), entry.closed_at))
        .collect();
    oldest.sort_by_key(|(_, closed_at)| *closed_at);
    for (id, _) in oldest.into_iter().take(overflow) {
        closed.remove(&id);
    }
}

fn record_closed(
    state: &mut HubState,
    view: &McpPendingElicitationView,
    reason: McpElicitationCloseReason,
    now: i64,
) {
    state.closed.insert(
        view.elicitation_id.clone(),
        ClosedEntry {
            session_code: view.session_code.clone(),
            run_code: view.run_code.clone(),
            reason,
            closed_at: now,
        },
    );
    prune_closed(&mut state.closed, now);
}

fn closed_error(entry: &ClosedEntry, session_code: &str) -> McpElicitationRespondError {
    if entry.session_code.as_deref() != Some(session_code) {
        return McpElicitationRespondError::SessionMismatch;
    }
    match entry.reason {
        McpElicitationCloseReason::Answered => McpElicitationRespondError::AlreadyAnswered,
        McpElicitationCloseReason::Expired => McpElicitationRespondError::Expired,
        McpElicitationCloseReason::Cancelled => McpElicitationRespondError::Cancelled,
    }
}

fn close_entry(
    state: &mut HubState,
    elicitation_id: &str,
    reason: McpElicitationCloseReason,
    decision: Option<McpElicitationDecision>,
    now: i64,
) -> Option<ResolvedNotice> {
    let mut entry = state.pending.remove(elicitation_id)?;
    if let Some(decision) = decision
        && let Some(responder) = entry.responder.take()
    {
        let _ = responder.send(decision);
    }
    record_closed(state, &entry.view, reason, now);
    Some(ResolvedNotice {
        view: entry.view,
        reason,
        publisher: entry.event_publisher,
    })
}

fn expire_stale_locked(state: &mut HubState, now: i64) -> Vec<ResolvedNotice> {
    let expired_ids: Vec<String> = state
        .pending
        .iter()
        .filter(|(_, entry)| entry.view.expires_at <= now)
        .map(|(id, _)| id.clone())
        .collect();
    let mut notices = Vec::with_capacity(expired_ids.len());
    for id in expired_ids {
        if let Some(notice) = close_entry(
            state,
            &id,
            McpElicitationCloseReason::Expired,
            Some(McpElicitationDecision::Cancel),
            now,
        ) {
            tracing::warn!(
                elicitation_id = %notice.view.elicitation_id,
                run_code = %notice.view.run_code,
                session_code = ?notice.view.session_code,
                server_code = %notice.view.server_code,
                "MCP elicitation expired"
            );
            notices.push(notice);
        }
    }
    prune_closed(&mut state.closed, now);
    notices
}

impl McpElicitationHub {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a pending elicitation and returns its id plus the receiver the
    /// MCP client handler awaits.
    pub fn register(
        &self,
        request: McpPendingElicitation,
    ) -> (
        McpPendingElicitationView,
        oneshot::Receiver<McpElicitationDecision>,
    ) {
        let now = now_millis();
        let ttl_seconds = request.ttl_seconds.min(24 * 60 * 60);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        prune_closed(&mut state.closed, now);
        let mut elicitation_id = new_elicitation_id();
        while state.pending.contains_key(&elicitation_id)
            || state.closed.contains_key(&elicitation_id)
        {
            elicitation_id = new_elicitation_id();
        }
        let expires_at = now.saturating_add(ttl_seconds.saturating_mul(1000) as i64);
        let view = McpPendingElicitationView {
            elicitation_id: elicitation_id.clone(),
            run_code: request.run_code,
            session_code: request.session_code,
            server_code: request.server_code,
            server_name: request.server_name,
            provider_id: request.provider_id,
            account_kind: request.account_kind,
            tool_name: request.tool_name,
            message: request.message,
            mode: request.mode,
            requested_schema: request.requested_schema,
            url: request.url,
            origin: request.origin,
            expires_at,
        };
        let (sender, receiver) = oneshot::channel();
        state.pending.insert(
            elicitation_id.clone(),
            PendingEntry {
                view: view.clone(),
                responder: Some(sender),
                event_publisher: request.event_publisher,
            },
        );
        drop(state);
        tracing::info!(
            elicitation_id = %elicitation_id,
            run_code = %view.run_code,
            session_code = ?view.session_code,
            server_code = %view.server_code,
            mode = ?view.mode,
            ttl_seconds,
            expires_at,
            "MCP elicitation registered"
        );
        (view, receiver)
    }

    /// Pending elicitations of one chat session, lazily expiring stale entries.
    pub fn pending_for_session(&self, session_code: &str) -> Vec<McpPendingElicitationView> {
        let now = now_millis();
        let (views, notices) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let notices = expire_stale_locked(&mut state, now);
            let mut views: Vec<_> = state
                .pending
                .values()
                .filter(|entry| entry.view.session_code.as_deref() == Some(session_code))
                .map(|entry| entry.view.clone())
                .collect();
            views.sort_by(|a, b| a.elicitation_id.cmp(&b.elicitation_id));
            (views, notices)
        };
        for notice in notices {
            notice.publish();
        }
        views
    }

    /// Looks up one elicitation without removing active entries, returning the
    /// precise terminal error (`Expired`, `Cancelled`, `AlreadyAnswered`,
    /// `SessionMismatch`, or `NotFound`) when it is no longer answerable.
    pub fn inspect(
        &self,
        session_code: &str,
        elicitation_id: &str,
    ) -> Result<McpPendingElicitationView, McpElicitationRespondError> {
        let now = now_millis();
        let (result, notice) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            prune_closed(&mut state.closed, now);
            if let Some(entry) = state.pending.get(elicitation_id) {
                if entry.view.session_code.as_deref() != Some(session_code) {
                    (Err(McpElicitationRespondError::SessionMismatch), None)
                } else if entry.view.expires_at <= now {
                    let notice = close_entry(
                        &mut state,
                        elicitation_id,
                        McpElicitationCloseReason::Expired,
                        Some(McpElicitationDecision::Cancel),
                        now,
                    );
                    (Err(McpElicitationRespondError::Expired), notice)
                } else {
                    (Ok(entry.view.clone()), None)
                }
            } else if let Some(closed) = state.closed.get(elicitation_id) {
                tracing::info!(
                    elicitation_id,
                    session_code,
                    run_code = %closed.run_code,
                    reason = closed.reason.as_str(),
                    "MCP elicitation inspect hit closed tombstone"
                );
                (Err(closed_error(closed, session_code)), None)
            } else {
                (Err(McpElicitationRespondError::NotFound), None)
            }
        };
        if let Some(notice) = notice {
            tracing::warn!(
                elicitation_id = %notice.view.elicitation_id,
                run_code = %notice.view.run_code,
                session_code = ?notice.view.session_code,
                server_code = %notice.view.server_code,
                "MCP elicitation expired on inspect"
            );
            notice.publish();
        }
        result
    }

    /// Delivers a user's decision to the waiting MCP client handler.
    pub fn respond(
        &self,
        session_code: &str,
        elicitation_id: &str,
        decision: McpElicitationDecision,
    ) -> Result<McpPendingElicitationView, McpElicitationRespondError> {
        let now = now_millis();
        let (result, notice) = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            prune_closed(&mut state.closed, now);
            if let Some(entry) = state.pending.get(elicitation_id) {
                if entry.view.session_code.as_deref() != Some(session_code) {
                    (Err(McpElicitationRespondError::SessionMismatch), None)
                } else if entry.view.expires_at <= now {
                    let notice = close_entry(
                        &mut state,
                        elicitation_id,
                        McpElicitationCloseReason::Expired,
                        Some(McpElicitationDecision::Cancel),
                        now,
                    );
                    (Err(McpElicitationRespondError::Expired), notice)
                } else {
                    let notice = close_entry(
                        &mut state,
                        elicitation_id,
                        McpElicitationCloseReason::Answered,
                        Some(decision),
                        now,
                    );
                    match notice {
                        Some(notice) => (Ok(notice.view.clone()), Some(notice)),
                        None => (Err(McpElicitationRespondError::NotFound), None),
                    }
                }
            } else if let Some(closed) = state.closed.get(elicitation_id) {
                (Err(closed_error(closed, session_code)), None)
            } else {
                (Err(McpElicitationRespondError::NotFound), None)
            }
        };
        if let Some(notice) = notice {
            match notice.reason {
                McpElicitationCloseReason::Answered => tracing::info!(
                    elicitation_id = %notice.view.elicitation_id,
                    run_code = %notice.view.run_code,
                    session_code = ?notice.view.session_code,
                    server_code = %notice.view.server_code,
                    "MCP elicitation answered"
                ),
                McpElicitationCloseReason::Expired => tracing::warn!(
                    elicitation_id = %notice.view.elicitation_id,
                    run_code = %notice.view.run_code,
                    session_code = ?notice.view.session_code,
                    server_code = %notice.view.server_code,
                    "MCP elicitation expired on respond"
                ),
                McpElicitationCloseReason::Cancelled => {}
            }
            notice.publish();
        }
        result
    }

    /// Cancels every pending elicitation owned by a run (run stopped, run
    /// failed, session removed, connection closed).
    pub fn cancel_run(&self, run_code: &str) {
        let now = now_millis();
        let notices = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = state
                .pending
                .iter()
                .filter(|(_, entry)| entry.view.run_code == run_code)
                .map(|(id, _)| id.clone())
                .collect();
            let mut notices = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(notice) = close_entry(
                    &mut state,
                    &id,
                    McpElicitationCloseReason::Cancelled,
                    Some(McpElicitationDecision::Cancel),
                    now,
                ) {
                    notices.push(notice);
                }
            }
            notices
        };
        for notice in notices {
            tracing::info!(
                elicitation_id = %notice.view.elicitation_id,
                run_code = %notice.view.run_code,
                session_code = ?notice.view.session_code,
                server_code = %notice.view.server_code,
                "MCP elicitation cancelled for run"
            );
            notice.publish();
        }
    }

    /// Cancels every pending elicitation of a chat session.
    pub fn cancel_session(&self, session_code: &str) {
        let now = now_millis();
        let notices = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = state
                .pending
                .iter()
                .filter(|(_, entry)| entry.view.session_code.as_deref() == Some(session_code))
                .map(|(id, _)| id.clone())
                .collect();
            let mut notices = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(notice) = close_entry(
                    &mut state,
                    &id,
                    McpElicitationCloseReason::Cancelled,
                    Some(McpElicitationDecision::Cancel),
                    now,
                ) {
                    notices.push(notice);
                }
            }
            notices
        };
        for notice in notices {
            tracing::info!(
                elicitation_id = %notice.view.elicitation_id,
                run_code = %notice.view.run_code,
                session_code = ?notice.view.session_code,
                server_code = %notice.view.server_code,
                "MCP elicitation cancelled for session"
            );
            notice.publish();
        }
    }

    /// Marks one pending entry as expired when the handler's TTL timer elapses.
    pub fn expire(&self, elicitation_id: &str) {
        let now = now_millis();
        let notice = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            close_entry(
                &mut state,
                elicitation_id,
                McpElicitationCloseReason::Expired,
                None,
                now,
            )
        };
        if let Some(notice) = notice {
            tracing::warn!(
                elicitation_id = %notice.view.elicitation_id,
                run_code = %notice.view.run_code,
                session_code = ?notice.view.session_code,
                server_code = %notice.view.server_code,
                "MCP elicitation expired by handler TTL"
            );
            notice.publish();
        }
    }

    /// Removes one pending entry on client cancellation or handler drop.
    /// If the entry has already passed `expires_at`, it is recorded as `Expired`
    /// rather than `Cancelled`. No-op if already closed.
    pub fn cancel_one(&self, elicitation_id: &str, source: &'static str) {
        let now = now_millis();
        let notice = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let reason = match state.pending.get(elicitation_id) {
                Some(entry) if entry.view.expires_at <= now => McpElicitationCloseReason::Expired,
                Some(_) => McpElicitationCloseReason::Cancelled,
                None => return,
            };
            close_entry(&mut state, elicitation_id, reason, None, now)
        };
        if let Some(notice) = notice {
            tracing::info!(
                elicitation_id = %notice.view.elicitation_id,
                run_code = %notice.view.run_code,
                session_code = ?notice.view.session_code,
                server_code = %notice.view.server_code,
                reason = notice.reason.as_str(),
                source,
                "MCP elicitation closed"
            );
            notice.publish();
        }
    }
}

/// Validates a form-mode answer against the server-provided restricted JSON
/// Schema. URL-mode answers carry no content.
pub fn validate_elicitation_content(
    schema: Option<&Value>,
    mode: McpElicitationRequestMode,
    content: Option<&Value>,
) -> Result<(), String> {
    match mode {
        McpElicitationRequestMode::Url => {
            if content.is_some_and(|value| !value.is_null()) {
                return Err("URL elicitation must not include form content".into());
            }
            Ok(())
        }
        McpElicitationRequestMode::Form => {
            let Some(schema) = schema else {
                return Ok(());
            };
            let value = content.unwrap_or(&Value::Null);
            let validator = jsonschema::options()
                .build(schema)
                .map_err(|error| error.to_string())?;
            if validator.is_valid(value) {
                Ok(())
            } else {
                Err(validator
                    .iter_errors(value)
                    .map(|error| error.to_string())
                    .collect::<Vec<_>>()
                    .join("; "))
            }
        }
    }
}
