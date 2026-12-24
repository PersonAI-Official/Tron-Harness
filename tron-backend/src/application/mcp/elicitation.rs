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
use serde_json::Value;
use tokio::sync::oneshot;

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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpElicitationRespondError {
    NotFound,
    SessionMismatch,
    Expired,
}

struct PendingEntry {
    view: McpPendingElicitationView,
    responder: Option<oneshot::Sender<McpElicitationDecision>>,
}

/// Pending elicitation table shared by the run-time client handler and the
/// chat HTTP adapter.
#[derive(Clone, Default)]
pub struct McpElicitationHub {
    pending: Arc<Mutex<HashMap<String, PendingEntry>>>,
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
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let mut elicitation_id = new_elicitation_id();
        while pending.contains_key(&elicitation_id) {
            elicitation_id = new_elicitation_id();
        }
        let expires_at = now_millis()
            .saturating_add(request.ttl_seconds.min(24 * 60 * 60).saturating_mul(1000) as i64);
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
        pending.insert(
            elicitation_id,
            PendingEntry {
                view: view.clone(),
                responder: Some(sender),
            },
        );
        (view, receiver)
    }

    /// Pending elicitations of one chat session, lazily expiring stale entries.
    pub fn pending_for_session(&self, session_code: &str) -> Vec<McpPendingElicitationView> {
        let now = now_millis();
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let expired: Vec<String> = pending
            .iter()
            .filter(|(_, entry)| entry.view.expires_at <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            if let Some(mut entry) = pending.remove(&id) {
                if let Some(responder) = entry.responder.take() {
                    let _ = responder.send(McpElicitationDecision::Cancel);
                }
            }
        }
        let mut views: Vec<_> = pending
            .values()
            .filter(|entry| entry.view.session_code.as_deref() == Some(session_code))
            .map(|entry| entry.view.clone())
            .collect();
        views.sort_by(|a, b| a.elicitation_id.cmp(&b.elicitation_id));
        views
    }

    /// Delivers a user's decision to the waiting MCP client handler.
    pub fn respond(
        &self,
        session_code: &str,
        elicitation_id: &str,
        decision: McpElicitationDecision,
    ) -> Result<McpPendingElicitationView, McpElicitationRespondError> {
        let now = now_millis();
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let entry = pending
            .get(elicitation_id)
            .ok_or(McpElicitationRespondError::NotFound)?;
        if entry.view.session_code.as_deref() != Some(session_code) {
            return Err(McpElicitationRespondError::SessionMismatch);
        }
        if entry.view.expires_at <= now {
            let mut entry = pending.remove(elicitation_id).expect("entry checked above");
            if let Some(responder) = entry.responder.take() {
                let _ = responder.send(McpElicitationDecision::Cancel);
            }
            return Err(McpElicitationRespondError::Expired);
        }
        let mut entry = pending
            .remove(elicitation_id)
            .ok_or(McpElicitationRespondError::NotFound)?;
        let view = entry.view.clone();
        if let Some(responder) = entry.responder.take() {
            let _ = responder.send(decision);
        }
        Ok(view)
    }

    /// Cancels every pending elicitation owned by a run (run stopped, session
    /// removed, connection closed).
    pub fn cancel_run(&self, run_code: &str) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<String> = pending
            .iter()
            .filter(|(_, entry)| entry.view.run_code == run_code)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if let Some(mut entry) = pending.remove(&id)
                && let Some(responder) = entry.responder.take()
            {
                let _ = responder.send(McpElicitationDecision::Cancel);
            }
        }
    }

    /// Cancels every pending elicitation of a chat session.
    pub fn cancel_session(&self, session_code: &str) {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<String> = pending
            .iter()
            .filter(|(_, entry)| entry.view.session_code.as_deref() == Some(session_code))
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            if let Some(mut entry) = pending.remove(&id)
                && let Some(responder) = entry.responder.take()
            {
                let _ = responder.send(McpElicitationDecision::Cancel);
            }
        }
    }

    /// Removes one pending entry without answering (client-side timeout). The
    /// dropped oneshot resolves the waiting handler as cancelled.
    pub fn forget(&self, elicitation_id: &str) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(elicitation_id);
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
