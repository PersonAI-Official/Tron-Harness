//! Submission snapshots are persisted with their input as contributor source
//! records. Only the latest input's snapshot enters the separate page block;
//! snapshots never enter model history or its compression input.
use super::dto::{AgentPageContext, AgentPageTarget};
use crate::domain::agent::{AgentMessage, AgentMessagePart};

const SNAPSHOT_KIND: &str = "tron_ui_page_context";
/// Serialized snapshot budget. Extended with capability page context: origin
/// ids, summary and structured plugin data all live inside this same bound.
const SNAPSHOT_BUDGET_BYTES: usize = 4096;
const PAGE_CONTEXT_DATA_BUDGET_BYTES: usize = 2048;

pub(crate) fn is_snapshot(part: &AgentMessagePart) -> bool {
    matches!(part, AgentMessagePart::Context { kind, .. } if kind == SNAPSHOT_KIND)
}

fn compact(value: Option<&str>, limit: usize) -> Option<String> {
    let text: String = value?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|ch| !ch.is_control())
        .take(limit)
        .collect();
    (!text.is_empty()).then_some(text)
}

pub(crate) fn normalized(snapshot: Option<&AgentPageContext>) -> Option<AgentPageContext> {
    let snapshot = snapshot?;
    let mut result = AgentPageContext {
        title: compact(snapshot.title.as_deref(), 80),
        path: compact(
            snapshot
                .path
                .as_deref()
                .and_then(|path| path.split(['?', '#']).next()),
            160,
        )
        .filter(|path| path.starts_with('/') && !path.starts_with("//")),
        tab_title: compact(snapshot.tab_title.as_deref(), 80),
        workspace_code: compact(snapshot.workspace_code.as_deref(), 128),
        workspace_name: compact(snapshot.workspace_name.as_deref(), 80),
        target: snapshot.target.as_ref().and_then(|target| {
            let key = compact(Some(&target.key), 48)?;
            if !key
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
            {
                return None;
            }
            Some(AgentPageTarget {
                key,
                value: compact(Some(&target.value), 128)?,
            })
        }),
        pack_id: compact(snapshot.pack_id.as_deref(), 128).filter(|value| {
            value
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
        }),
        surface_id: compact(snapshot.surface_id.as_deref(), 64).filter(|value| {
            value
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-'))
        }),
        summary: compact(snapshot.summary.as_deref(), 512),
        data: snapshot.data.as_ref().and_then(|value| {
            if value.is_null() {
                return None;
            }
            // Bound the structured payload before it enters the snapshot; an
            // oversized plugin state is dropped instead of silently truncated
            // into invalid/meaningless JSON.
            serde_json::to_vec(value)
                .ok()
                .filter(|bytes| bytes.len() <= PAGE_CONTEXT_DATA_BUDGET_BYTES)
                .map(|_| value.clone())
        }),
    };
    if result.title == result.tab_title {
        result.tab_title = None;
    }
    // Bound the serialized snapshot, including Unicode and JSON escaping. Drop
    // labels before locators rather than shortening a business identifier again.
    for field in 0..8 {
        if serde_json::to_vec(&result).ok()?.len() <= SNAPSHOT_BUDGET_BYTES {
            break;
        }
        match field {
            0 => result.tab_title = None,
            1 => result.workspace_name = None,
            2 => result.title = None,
            3 => result.workspace_code = None,
            4 => result.target = None,
            5 => result.data = None,
            6 => result.summary = None,
            _ => {
                // Origin ids are locators: dropped only after every label,
                // summary and structured payload has been removed.
                result.pack_id = None;
                result.surface_id = None;
            }
        }
    }
    if result.title.is_none()
        && result.path.is_none()
        && result.tab_title.is_none()
        && result.workspace_code.is_none()
        && result.workspace_name.is_none()
        && result.target.is_none()
        && result.pack_id.is_none()
        && result.surface_id.is_none()
        && result.summary.is_none()
        && result.data.is_none()
    {
        return None;
    }
    Some(result)
}

pub(crate) fn record_snapshot(
    message: &mut AgentMessage,
    snapshot: Option<&AgentPageContext>,
    locale: &str,
) {
    let Some(snapshot) = normalized(snapshot) else {
        return;
    };
    let metadata = serde_json::to_value(snapshot).expect("page context is JSON serializable");
    let label = tron_i18n::t!("agent.page_context.snapshot_label", locale = locale);
    message.parts.insert(
        0,
        AgentMessagePart::Context {
            kind: SNAPSHOT_KIND.into(),
            text: format!("{label}: {metadata}"),
            metadata: Some(metadata),
        },
    );
}
