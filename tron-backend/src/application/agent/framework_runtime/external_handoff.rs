//! Bidirectional cross-agent context handoff for external agent runs.
//!
//! External runtimes own their context; the Framework external loop commits
//! their transcript as history records, so Tron only keeps the resumption
//! cursor and builds the handoff preamble from the session's history.

use crate::application::agent::AgentInvocationError;
use eliteforge_agent_core as fw;
use std::collections::HashMap;

pub(super) const MAX_HANDOFF_CHARS: usize = 24_000;
const HISTORY_PAGE_LIMIT: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HandoffEntry {
    pub(super) role: fw::Role,
    pub(super) text: String,
}

pub(super) fn cursor_key(adapter: &str, agent_code: &str) -> String {
    format!("tron.external-cursor/{adapter}/{agent_code}")
}

pub(super) async fn read_cursor(
    framework: &eliteforge_agent_framework::Framework,
    session: &str,
    adapter: &str,
    agent_code: &str,
) -> Result<Option<(u64, serde_json::Value)>, AgentInvocationError> {
    let sessions = framework
        .sessions()
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
    let existing = sessions
        .read_context(session, &cursor_key(adapter, agent_code))
        .await
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
    Ok(existing)
}

pub(super) async fn write_cursor(
    framework: &eliteforge_agent_framework::Framework,
    session: &str,
    adapter: &str,
    agent_code: &str,
    native_session_id: &str,
    expected_revision: Option<u64>,
    run_code: &str,
) -> Result<(), AgentInvocationError> {
    let sessions = framework
        .sessions()
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
    sessions
        .write_context(
            session,
            &cursor_key(adapter, agent_code),
            expected_revision,
            serde_json::json!({ "syncedRunId": run_code, "sessionId": native_session_id }),
        )
        .await
        .map(|_| ())
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))
}

pub(super) async fn prepare_handoff_preamble(
    framework: &eliteforge_agent_framework::Framework,
    session: &str,
    current_run_code: &str,
    adapter: &str,
    agent_code: &str,
    native_session_id: Option<&str>,
) -> Result<(Option<u64>, Option<String>), AgentInvocationError> {
    let cursor = read_cursor(framework, session, adapter, agent_code).await?;
    let expected_revision = cursor.as_ref().map(|(revision, _)| *revision);
    let synced_run_id = cursor.as_ref().and_then(|(_, value)| {
        let native_id = native_session_id?;
        if value["sessionId"]
            .as_str()
            .is_some_and(|saved| saved != native_id)
        {
            return None;
        }
        value["syncedRunId"].as_str()
    });
    let history = framework
        .history()
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
    let entries =
        collect_unseen_entries(&history, session, current_run_code, synced_run_id).await?;
    let preamble = build_handoff_preamble(&entries, MAX_HANDOFF_CHARS);
    Ok((expected_revision, preamble))
}

async fn collect_unseen_entries(
    history: &fw::HistoryService,
    session: &str,
    current_run_code: &str,
    synced_run_id: Option<&str>,
) -> Result<Vec<HandoffEntry>, AgentInvocationError> {
    let mut cursor = None;
    let mut newest_first = Vec::new();
    let mut bytes = 0usize;

    'pages: loop {
        let page = history
            .read_session(
                session,
                fw::HistoryQuery {
                    limit: HISTORY_PAGE_LIMIT,
                    cursor: cursor.take(),
                },
            )
            .await
            .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?;

        let mut messages_by_run = messages_by_run(page.records.messages);
        // Framework pages are ordered by persisted turn and message position.
        for run in page.runs.into_iter().rev() {
            let run_code = run.id.to_string();
            if synced_run_id == Some(run_code.as_str()) {
                break 'pages;
            }
            if run.status != fw::HistoryStatus::Completed || run_code == current_run_code {
                continue;
            }
            for message in messages_by_run.remove(&run.id).into_iter().flatten().rev() {
                let text = extract_plain_text(&message.content);
                if !text.is_empty() {
                    bytes += text.len();
                    newest_first.push(HandoffEntry {
                        role: message.role,
                        text,
                    });
                    if bytes >= MAX_HANDOFF_CHARS {
                        break 'pages;
                    }
                }
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }

    newest_first.reverse();
    Ok(newest_first)
}

fn messages_by_run(
    messages: Vec<fw::HistoryMessage>,
) -> HashMap<fw::RunId, Vec<fw::HistoryMessage>> {
    let mut by_run: HashMap<_, Vec<_>> = HashMap::new();
    for message in messages {
        if message.status == fw::HistoryStatus::Completed
            && matches!(message.role, fw::Role::User | fw::Role::Assistant)
        {
            by_run.entry(message.run_id).or_default().push(message);
        }
    }
    by_run
}

fn extract_plain_text(blocks: &[fw::HistoryContentBlock]) -> String {
    blocks
        .iter()
        .filter_map(|block| match block {
            fw::HistoryContentBlock::Text { text } => {
                let trimmed = text.trim();
                (!trimmed.is_empty()).then_some(trimmed)
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn build_handoff_preamble(entries: &[HandoffEntry], max_chars: usize) -> Option<String> {
    if entries.is_empty() || max_chars == 0 {
        return None;
    }

    let mut selected = Vec::new();
    let mut used_chars = 0usize;
    for entry in entries.iter().rev() {
        let role_label = match entry.role {
            fw::Role::User => "User",
            fw::Role::Assistant => "Assistant",
            _ => continue,
        };
        let formatted = format!("{role_label}: {}", entry.text.trim());
        let separator = if selected.is_empty() { 0 } else { 2 };
        if used_chars + separator + formatted.len() <= max_chars {
            used_chars += separator + formatted.len();
            selected.push(formatted);
        } else if selected.is_empty() {
            selected.push(truncate_utf8(&formatted, max_chars));
            break;
        } else {
            break;
        }
    }

    if selected.is_empty() {
        return None;
    }
    selected.reverse();
    Some(format!(
        "[Cross-agent conversation handoff: prior turns from this session]\n{}\n[End of handoff context. Current user request follows:]",
        selected.join("\n\n")
    ))
}

fn truncate_utf8(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_owned();
    }
    let suffix = "...[truncated]";
    let budget = max_bytes.saturating_sub(suffix.len());
    let mut end = budget.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &text[..end], suffix)
}
