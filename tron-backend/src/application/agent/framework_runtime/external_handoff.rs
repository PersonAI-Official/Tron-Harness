//! Bidirectional cross-agent context handoff for external agent runs.

use super::FrameworkHost;
use crate::application::agent::AgentInvocationError;
use eliteforge_agent_core as fw;
use std::collections::HashMap;

impl FrameworkHost {
    pub(super) async fn restore_legacy_external_transcript(
        &self,
        session: &str,
    ) -> Result<(), fw::StateError> {
        let db = self.shared_database().await.map_err(storage_error)?;
        let session_id = session.to_owned();
        let needs_restore = db
            .call_read(move |connection| {
                connection.query_row(
                    "SELECT EXISTS(
                     SELECT 1 FROM ef_session_context WHERE session_id=?1
                     AND (key LIKE 'tron.external/%' OR (key='tron.external-reference' AND json_type(value, '$.sessionId')='text'))
                 ) AND NOT EXISTS(
                     SELECT 1 FROM ef_conversations WHERE session=?1 AND branch='main'
                 )",
                    [&session_id],
                    |row| row.get::<_, bool>(0),
                )
            })
            .await
            .map_err(storage_error)?;
        if !needs_restore {
            return Ok(());
        }

        let framework = self.storage_framework().await.map_err(storage_error)?;
        let history = framework.history().map_err(storage_error)?;
        let services = framework.services().map_err(storage_error)?;
        let conversations = services
            .get::<fw::ConversationStoreService>()
            .ok_or_else(|| fw::StateError::Backend("conversation storage unavailable".into()))?;
        db.transaction(async {
            let mut cursor = None;
            let mut newest_turns = Vec::new();
            let mut bytes = 0;
            'pages: loop {
                let page = history.read_session(session, fw::HistoryQuery {
                    limit: HISTORY_PAGE_LIMIT,
                    cursor,
                }).await?;
                let mut by_run = messages_by_run(page.records.messages);
                for run in page.runs.into_iter().rev() {
                    if run.status != fw::HistoryStatus::Completed {
                        continue;
                    }
                    let Some(messages) = by_run.remove(&run.id) else {
                        continue;
                    };
                    let mut user = Vec::new();
                    let mut assistant = Vec::new();
                    for message in messages {
                        let text = extract_plain_text(&message.content);
                        if !text.is_empty() {
                            match message.role {
                                fw::Role::User => user.push(text),
                                fw::Role::Assistant => assistant.push(text),
                                _ => {}
                            }
                        }
                    }
                    let messages = plain_text_pair(&user.join("\n\n"), &assistant.join("\n\n"));
                    if !messages.is_empty() {
                        let turn_bytes = serde_json::to_vec(&messages).map_err(storage_error)?.len();
                        if newest_turns.len() >= 1000 || bytes + turn_bytes > 8 * 1024 * 1024 {
                            break 'pages;
                        }
                        bytes += turn_bytes;
                        newest_turns.push((run.id.to_string(), messages));
                    }
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
            let mut messages = Vec::new();
            let mut spans = Vec::new();
            for (run_id, turn) in newest_turns.into_iter().rev() {
                let start = messages.len();
                messages.extend(turn);
                spans.push((run_id, start, messages.len()));
            }
            let mut lease = conversations.0.open_branch(&fw::ConversationKey::new(session))
                .await.map_err(storage_error)?;
            let snapshot = lease.snapshot().await.map_err(storage_error)?;
            // Another admitted run may have restored the main branch first.
            if snapshot.revision != 0 || messages.is_empty() {
                return lease.finish(fw::ConversationOutcome::Completed).await.map_err(storage_error);
            }
            if let Err(error) = lease.append_at(0, &messages).await {
                let _ = lease.finish(fw::ConversationOutcome::Failed).await;
                return Err(storage_error(error));
            }
            lease.finish(fw::ConversationOutcome::Completed).await.map_err(storage_error)?;
            let session = session.to_owned();
            db.call(move |connection| {
                let mut insert = connection.prepare(
                    "INSERT INTO ef_history_transcript_spans(run_id,session_id,branch,generation,start,end)
                     VALUES (?1,?2,'main',?3,?4,?5)",
                )?;
                for (run_id, start, end) in spans {
                    insert.execute(rusqlite::params![run_id, session, snapshot.generation, start, end])?;
                }
                Ok::<_, rusqlite::Error>(())
            }).await.map_err(storage_error)?;
            Ok(())
        }).await
    }
}

fn storage_error(error: impl std::fmt::Display) -> fw::StateError {
    fw::StateError::Backend(error.to_string())
}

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

pub(super) async fn sync_main_conversation(
    store: &dyn fw::ConversationStore,
    session: &str,
    user_text: &str,
    assistant_text: &str,
) -> Result<Option<(String, u64, u64)>, AgentInvocationError> {
    let messages = plain_text_pair(user_text, assistant_text);
    if messages.is_empty() {
        return Ok(None);
    }

    let mut lease = store
        .open_branch(&fw::ConversationKey::new(session))
        .await
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
    let snapshot = lease
        .snapshot()
        .await
        .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?;
    if let Err(error) = lease.append_at(snapshot.revision, &messages).await {
        let _ = lease.finish(fw::ConversationOutcome::Failed).await;
        return Err(AgentInvocationError::RuntimeFailed(error.to_string()));
    }
    lease
        .finish(fw::ConversationOutcome::Completed)
        .await
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
    Ok(Some((
        snapshot.generation,
        snapshot.revision,
        snapshot.revision + messages.len() as u64,
    )))
}

fn plain_text_pair(user_text: &str, assistant_text: &str) -> Vec<fw::Message> {
    let mut messages = Vec::new();
    if !user_text.trim().is_empty() {
        messages.push(fw::Message::user(user_text));
    }
    if !assistant_text.trim().is_empty() {
        messages.push(fw::Message::assistant(assistant_text));
    }
    messages
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::agent::framework_runtime::FrameworkHost;

    #[test]
    fn handoff_preamble_prioritizes_most_recent_turns_and_caps_size() {
        let entries = vec![
            HandoffEntry {
                role: fw::Role::User,
                text: "oldest turn ".repeat(40),
            },
            HandoffEntry {
                role: fw::Role::Assistant,
                text: "middle reply".into(),
            },
            HandoffEntry {
                role: fw::Role::User,
                text: "newest question".into(),
            },
        ];
        let preamble = build_handoff_preamble(&entries, 120).expect("preamble");
        assert!(preamble.contains("newest question"));
        assert!(preamble.contains("middle reply"));
        assert!(!preamble.contains("oldest turn"));
    }

    #[tokio::test]
    async fn sync_main_conversation_appends_non_empty_pair_and_skips_empty() {
        let host = FrameworkHost::temporary(None).expect("create temporary host");
        let framework = host.framework().await.expect("framework");
        let store = framework
            .services()
            .expect("services")
            .get::<fw::ConversationStoreService>()
            .expect("conversation store")
            .0
            .clone();

        let session_id = "sess-ext-sync-1";
        // Empty pair should succeed without error and leave branch empty.
        sync_main_conversation(store.as_ref(), session_id, "   ", "")
            .await
            .expect("empty sync succeeds");

        sync_main_conversation(store.as_ref(), session_id, "hello codex", "hi from codex")
            .await
            .expect("non-empty sync succeeds");

        let history = store.history(session_id).await.expect("read history");
        let main = history
            .into_iter()
            .find(|s| s.key.branch == "main")
            .expect("main branch exists");
        assert_eq!(main.messages.len(), 2);
        assert_eq!(main.messages[0].role, fw::Role::User);
        assert_eq!(main.messages[0].content.text(), "hello codex");
        assert_eq!(main.messages[1].role, fw::Role::Assistant);
        assert_eq!(main.messages[1].content.text(), "hi from codex");
    }

    #[tokio::test]
    async fn external_cursor_round_trip_in_session_context() {
        let host = FrameworkHost::temporary(None).expect("create temporary host");
        let framework = host.framework().await.expect("framework");
        let session_id = "sess-cursor-1";
        let mut record = fw::SessionRecord::new(session_id);
        record.id = session_id.into();
        framework
            .sessions()
            .expect("sessions")
            .create(record)
            .await
            .expect("create session");

        assert!(
            read_cursor(&framework, session_id, "CODEX_EXEC", "codex")
                .await
                .expect("read missing cursor")
                .is_none()
        );
        write_cursor(
            &framework,
            session_id,
            "CODEX_EXEC",
            "codex",
            "native-1",
            None,
            "run-1",
        )
        .await
        .expect("write cursor");
        let (rev, run_id) = read_cursor(&framework, session_id, "CODEX_EXEC", "codex")
            .await
            .expect("read cursor")
            .expect("cursor present");
        assert_eq!(run_id["syncedRunId"].as_str(), Some("run-1"));

        write_cursor(
            &framework,
            session_id,
            "CODEX_EXEC",
            "codex",
            "native-1",
            Some(rev),
            "run-2",
        )
        .await
        .expect("update cursor");
        let (_, run_id_2) = read_cursor(&framework, session_id, "CODEX_EXEC", "codex")
            .await
            .expect("read updated cursor")
            .expect("cursor present");
        assert_eq!(run_id_2["syncedRunId"].as_str(), Some("run-2"));
    }
}
