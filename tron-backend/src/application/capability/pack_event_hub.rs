//! Per-capability-pack realtime event fan-out.
//!
//! One [`PackEventHub`] is shared by the HTTP SSE endpoint, the Agent-run tool
//! middleware and the direct surface invocation path. Each pack owns an
//! independent broadcast channel so a subscriber can only observe the events
//! of the pack it subscribed to.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;

/// Per-pack broadcast capacity. Slow SSE clients observe `Lagged` and the
/// stream keeps running with the newest events instead of blocking producers.
const PACK_EVENT_CAPACITY: usize = 256;

/// One event delivered on `GET /api/v1/capabilities/packs/{id}/events`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PackEvent {
    pub pack_id: String,
    pub topic: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    pub timestamp: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl PackEvent {
    fn now() -> String {
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }

    pub fn tool_completed(pack_id: &str, tool_name: &str, call_name: &str, ok: bool) -> Self {
        Self {
            pack_id: pack_id.to_owned(),
            topic: "tool.completed".into(),
            tool_name: Some(tool_name.to_owned()),
            call_name: Some(call_name.to_owned()),
            ok: Some(ok),
            timestamp: Self::now(),
            data: None,
        }
    }

    pub fn custom(pack_id: &str, topic: &str, data: Value) -> Self {
        Self {
            pack_id: pack_id.to_owned(),
            topic: topic.to_owned(),
            tool_name: None,
            call_name: None,
            ok: None,
            timestamp: Self::now(),
            data: Some(data),
        }
    }

    pub fn invalidated(pack_id: &str) -> Self {
        Self {
            pack_id: pack_id.to_owned(),
            topic: "pack.invalidated".into(),
            tool_name: None,
            call_name: None,
            ok: None,
            timestamp: Self::now(),
            data: None,
        }
    }
}

/// Broadcast event hub isolated per capability pack.
#[derive(Clone)]
pub struct PackEventHub {
    channels: Arc<Mutex<HashMap<String, broadcast::Sender<PackEvent>>>>,
}

impl Default for PackEventHub {
    fn default() -> Self {
        Self::new()
    }
}

impl PackEventHub {
    pub fn new() -> Self {
        Self {
            channels: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Subscribe to one pack's events. A channel is created on demand so an
    /// SSE connection is ready as soon as it connects, while disconnected
    /// channels are reclaimed instead of accumulating for every installed pack.
    pub fn subscribe(&self, pack_id: &str) -> broadcast::Receiver<PackEvent> {
        let mut channels = self
            .channels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        channels.retain(|_, sender| sender.receiver_count() > 0);
        channels
            .entry(pack_id.to_owned())
            .or_insert_with(|| {
                let (sender, _) = broadcast::channel(PACK_EVENT_CAPACITY);
                sender
            })
            .subscribe()
    }

    /// Publish an event to every current subscriber of `pack_id`.
    pub fn publish(&self, pack_id: &str, event: PackEvent) {
        let sender = {
            let mut channels = self
                .channels
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match channels.get(pack_id) {
                Some(sender) if sender.receiver_count() > 0 => Some(sender.clone()),
                Some(_) => {
                    // Every SSE subscriber has disconnected: reclaim the
                    // channel and drop this event instead of leaking memory.
                    channels.remove(pack_id);
                    None
                }
                None => None,
            }
        };
        // No subscribers is a normal condition: the event is dropped without
        // creating a channel for it.
        if let Some(sender) = sender {
            let _ = sender.send(event);
        }
    }

    pub fn publish_tool_completed(
        &self,
        pack_id: &str,
        tool_name: &str,
        call_name: &str,
        ok: bool,
    ) {
        self.publish(
            pack_id,
            PackEvent::tool_completed(pack_id, tool_name, call_name, ok),
        );
    }

    /// Publish a custom Tier 3 sidecar topic (`PageSession::publish`).
    pub fn publish_custom(&self, pack_id: &str, topic: &str, data: Value) {
        let topic = topic.trim();
        if topic.is_empty() {
            tracing::warn!(pack_id, "ignoring empty capability pack event topic");
            return;
        }
        self.publish(pack_id, PackEvent::custom(pack_id, topic, data));
    }

    pub fn publish_invalidated(&self, pack_id: &str) {
        self.publish(pack_id, PackEvent::invalidated(pack_id));
    }

    /// Close one pack's channel and release its memory. Existing SSE streams
    /// observe `RecvError::Closed` and terminate; later subscribers start a
    /// fresh channel. Called when a pack is disabled/uninstalled/reloaded.
    pub fn remove(&self, pack_id: &str) {
        let mut channels = self
            .channels
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        channels.remove(pack_id);
    }
}
