use eliteforge_agent_core as fw;

use crate::shared::time::timestamp_to_millis;

/// One source message normalized from Framework history or legacy `tron.message` events.
struct SourceMessage {
    id: String,
    run_code: Option<String>,
    role: ChatMessageRole,
    channel: ChatMessageChannel,
    actor: String,
    text: String,
    timestamp_ms: i64,
}

/// A single copied bubble inside a branched turn.
struct BranchItem {
    role: ChatMessageRole,
    channel: ChatMessageChannel,
    actor: String,
    text: String,
    timestamp_ms: i64,
}

/// One branched turn: the prompt and every answer bubble that followed it.
struct BranchTurn {
    items: Vec<BranchItem>,
    started_at_ms: i64,
    finished_at_ms: i64,
}

struct PreparedBranch {
    history_runs: Vec<fw::HistoryRun>,
    history_messages: Vec<(usize, fw::HistoryMessage)>,
    conversation_messages: Vec<fw::Message>,
    turn_spans: Vec<(String, i64, i64)>,
    events: Vec<fw::SessionEvent>,
    last_managed_run: Option<fw::ManagedRun>,
}

impl ChatService {
    /// Copy one conversation's text history into a new session so the host can
    /// keep talking in the branched context. Branch turns keep their original
    /// roles, actors and timestamps; tool telemetry and delivered files are not
    /// replayed because their run and resource identities belong to the source.
    pub async fn branch_session(
        &self,
        source_session_code: &str,
        anchor_message_code: &str,
        user_code: Option<String>,
    ) -> Result<ChatSession, ChatError> {
        let source = self.repository().get_session(source_session_code)?;
        if source.status != ChatSessionStatus::Active {
            return Err(ChatError::SessionArchived);
        }
        if source.source_code.as_deref().is_some_and(|code| {
            code.starts_with("__assistant:") || code.starts_with("__knowledge:")
        }) {
            return Err(ChatError::WorkspaceForbidden);
        }
        let turns = self.collect_branch_turns(&source, anchor_message_code).await?;
        if turns.is_empty() {
            return Err(ChatError::MessageNotFound);
        }
        let title = self.next_branch_title(&source)?;
        let now = current_timestamp();
        let session = ChatSession {
            execution_mode: source.execution_mode,
            plan_mode: source.plan_mode,
            id: self
                .id_provider
                .next_id()
                .map_err(|_| ChatError::StorageFailure)?
                .value(),
            session_code: fw::SessionRecord::new("").id,
            workspace_code: source.workspace_code.clone(),
            project_code: source.project_code.clone(),
            directory_code: source.directory_code.clone(),
            working_directory_code: source.working_directory_code.clone(),
            user_code,
            task_code: source.task_code.clone(),
            source_type: source.source_type,
            source_code: None,
            agent_code: source.agent_code.clone(),
            system_agent_session_id: None,
            title,
            status: ChatSessionStatus::Active,
            sort_order: None,
            last_run_code: None,
            last_run_status: None,
            created_at: now.clone(),
            updated_at: now,
        };
        self.repository().create_session(&session)?;
        if let Err(error) = self.write_branch_history(&session, &turns).await {
            tracing::warn!(
                source_session_code,
                branched_session_code = %session.session_code,
                ?error,
                "failed to persist branched chat history"
            );
            // Never leave an empty placeholder behind when the copy fails.
            let _ = self.repository().delete_session(&session.session_code);
            return Err(error);
        }
        self.repository().get_session(&session.session_code)
    }

    /// Build copied turns up to `anchor_message_code` from Framework history,
    /// falling back to `tron.message` events for legacy sessions or the brief
    /// post-stream window before `loadHistory` refreshes message IDs.
    async fn collect_branch_turns(
        &self,
        source: &ChatSession,
        anchor_message_code: &str,
    ) -> Result<Vec<BranchTurn>, ChatError> {
        let default_channel = match source.source_type {
            ChatSessionSourceType::Task => ChatMessageChannel::TaskAgent,
            _ => ChatMessageChannel::MainAgent,
        };
        let actor_fallback = source
            .agent_code
            .as_deref()
            .filter(|code| !code.trim().is_empty())
            .unwrap_or(MAIN_AGENT_CODE);

        let history_messages = self
            .load_source_history_messages(&source.session_code)
            .await?;
        if !history_messages.is_empty() {
            let source_messages: Vec<SourceMessage> = history_messages
                .into_iter()
                .filter_map(|message| {
                    history_to_source_message(message, default_channel, actor_fallback)
                })
                .collect();
            let anchor = match source_messages
                .iter()
                .position(|message| message.id == anchor_message_code)
            {
                Some(index) => index,
                None => {
                    let legacy_messages = self.repository().list_messages(&source.session_code)?;
                    let event_message = legacy_messages
                        .iter()
                        .find(|message| message.message_code == anchor_message_code)
                        .ok_or(ChatError::MessageNotFound)?;
                    resolve_history_anchor_from_event(&source_messages, event_message)
                        .ok_or(ChatError::MessageNotFound)?
                }
            };
            return Ok(branch_turns(&source_messages[..=anchor]));
        }

        let legacy_messages = self.repository().list_messages(&source.session_code)?;
        let anchor = legacy_messages
            .iter()
            .position(|message| message.message_code == anchor_message_code)
            .ok_or(ChatError::MessageNotFound)?;
        let source_messages: Vec<SourceMessage> = legacy_messages[..=anchor]
            .iter()
            .map(chat_to_source_message)
            .collect();
        Ok(branch_turns(&source_messages))
    }

    async fn load_source_history_messages(
        &self,
        session_code: &str,
    ) -> Result<Vec<fw::HistoryMessage>, ChatError> {
        let Some(host) = self.framework_host() else {
            return Ok(Vec::new());
        };
        let framework = host
            .storage_framework()
            .await
            .map_err(|_| ChatError::StorageFailure)?;
        let history = framework
            .history()
            .map_err(|_| ChatError::StorageFailure)?;

        for attempt in 0..3 {
            let mut pages = Vec::new();
            let mut cursor = None;
            let mut conflict = false;
            loop {
                match history
                    .read_session(
                        session_code,
                        fw::HistoryQuery {
                            limit: 100,
                            cursor: cursor.take(),
                        },
                    )
                    .await
                {
                    Ok(page) => {
                        pages.push(page.records.messages);
                        cursor = page.next_cursor;
                        if cursor.is_none() {
                            break;
                        }
                    }
                    Err(fw::StateError::NotFound) => return Ok(Vec::new()),
                    Err(fw::StateError::Conflict) if attempt < 2 => {
                        conflict = true;
                        break;
                    }
                    Err(_) => return Err(ChatError::StorageFailure),
                }
            }
            if !conflict {
                return Ok(pages.into_iter().rev().flatten().collect());
            }
        }

        Err(ChatError::StorageFailure)
    }

    /// `旧名称 (2)`, `旧名称 (3)` … so repeated branches stay distinguishable.
    fn next_branch_title(&self, source: &ChatSession) -> Result<String, ChatError> {
        let base = branch_title_base(&source.title);
        let mut next = branch_title_index(&source.title, &base).unwrap_or(1);
        for session in self.repository().list_sessions()? {
            if session.workspace_code != source.workspace_code {
                continue;
            }
            if branch_title_base(&session.title) != base {
                continue;
            }
            if let Some(index) = branch_title_index(&session.title, &base) {
                next = next.max(index);
            }
        }
        Ok(format!("{base} ({})", next + 1))
    }

    async fn write_branch_history(
        &self,
        session: &ChatSession,
        turns: &[BranchTurn],
    ) -> Result<(), ChatError> {
        let host = self.framework_host().ok_or(ChatError::StorageFailure)?;
        let db = host
            .shared_database()
            .await
            .map_err(|_| ChatError::StorageFailure)?;
        let framework = host
            .storage_framework()
            .await
            .map_err(|_| ChatError::StorageFailure)?;
        let sessions = framework
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?;
        let conversations = framework
            .services()
            .map_err(|_| ChatError::StorageFailure)?
            .get::<fw::ConversationStoreService>()
            .ok_or(ChatError::StorageFailure)?;

        let session_code = session.session_code.clone();
        let actor_fallback = session
            .agent_code
            .clone()
            .unwrap_or_else(|| MAIN_AGENT_CODE.to_string());
        let prepared = self.prepare_branch(&session_code, &actor_fallback, turns)?;
        let PreparedBranch {
            history_runs,
            history_messages,
            conversation_messages,
            turn_spans,
            mut events,
            last_managed_run,
        } = prepared;

        let conversation_key = fw::ConversationKey::new(session_code.clone());
        let session_for_db = session_code.clone();

        db.transaction(async {
            let mut lease = conversations
                .0
                .open_branch(&conversation_key)
                .await
                .map_err(|error| fw::StateError::Backend(error.to_string()))?;
            let snapshot = lease
                .snapshot()
                .await
                .map_err(|error| fw::StateError::Backend(error.to_string()))?;
            if let Err(error) = lease
                .append_at(snapshot.revision, &conversation_messages)
                .await
            {
                let _ = lease.finish(fw::ConversationOutcome::Failed).await;
                return Err(fw::StateError::Backend(error.to_string()));
            }
            lease
                .finish(fw::ConversationOutcome::Completed)
                .await
                .map_err(|error| fw::StateError::Backend(error.to_string()))?;

            for event in events.drain(..) {
                sessions
                    .store
                    .append_event(event)
                    .await
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?;
            }

            let generation = snapshot.generation;
            db.call(move |connection| {
                for run in &history_runs {
                    let record = serde_json::to_string(run).map_err(|error| {
                        rusqlite::Error::ToSqlConversionFailure(Box::new(error))
                    })?;
                    connection.execute(
                        "INSERT INTO ef_history_runs(id,session_id,owner_session_id,root_run_id,active,record)
                         VALUES (?1,?2,?3,?4,0,?5)",
                        rusqlite::params![
                            run.id.to_string(),
                            run.session_id,
                            run.session_id,
                            run.root_run_id.to_string(),
                            record
                        ],
                    )?;
                }
                for (position, message) in &history_messages {
                    let record = serde_json::to_string(message).map_err(|error| {
                        rusqlite::Error::ToSqlConversionFailure(Box::new(error))
                    })?;
                    connection.execute(
                        "INSERT INTO ef_history_messages(id,run_id,session_id,position,record)
                         VALUES (?1,?2,?3,?4,?5)",
                        rusqlite::params![
                            message.id,
                            message.run_id.to_string(),
                            session_for_db,
                            *position as i64,
                            record
                        ],
                    )?;
                }
                connection.execute(
                    "INSERT INTO ef_history_versions(session_id, version) VALUES (?1, ?2)
                     ON CONFLICT(session_id) DO UPDATE SET version = excluded.version",
                    rusqlite::params![session_for_db, fw::RunId::new_v4().to_string()],
                )?;
                for (run_id, start, end) in &turn_spans {
                    connection.execute(
                        "INSERT INTO ef_history_transcript_spans(run_id,session_id,branch,generation,start,end)
                         VALUES (?1,?2,'main',?3,?4,?5)",
                        rusqlite::params![run_id, session_for_db, generation, start, end],
                    )?;
                }
                if let Some(run) = &last_managed_run {
                    let record = serde_json::to_string(run).map_err(|error| {
                        rusqlite::Error::ToSqlConversionFailure(Box::new(error))
                    })?;
                    connection.execute(
                        "INSERT INTO ef_runs(id,session_id,owner_session_id,scope,status,lease_until,record)
                         VALUES (?1,?2,?3,?4,'COMPLETED',0,?5)",
                        rusqlite::params![
                            run.id.to_string(),
                            run.session_id,
                            run.session_id,
                            run.execution_scope,
                            record
                        ],
                    )?;
                }
                Ok::<_, rusqlite::Error>(())
            })
            .await
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
            Ok::<_, fw::StateError>(())
        })
        .await
        .map_err(|_| ChatError::StorageFailure)?;

        Ok(())
    }

    fn prepare_branch(
        &self,
        session_code: &str,
        actor_fallback: &str,
        turns: &[BranchTurn],
    ) -> Result<PreparedBranch, ChatError> {
        let mut history_runs = Vec::with_capacity(turns.len());
        let mut history_messages = Vec::new();
        let mut conversation_messages = Vec::new();
        let mut turn_spans = Vec::new();
        let mut events = Vec::new();
        let mut last_managed_run = None;

        for turn in turns {
            let run_id = fw::RunId::new_v4();
            let started_ms = turn.started_at_ms.max(0) as u64;
            let finished_ms = turn.finished_at_ms.max(turn.started_at_ms).max(0) as u64;
            history_runs.push(fw::HistoryRun {
                id: run_id,
                session_id: session_code.to_owned(),
                parent_run_id: None,
                root_run_id: run_id,
                status: fw::HistoryStatus::Completed,
                started_at_ms: started_ms,
                finished_at_ms: Some(finished_ms),
                error: None,
            });

            let span_start = conversation_messages.len();
            for (position, item) in turn.items.iter().enumerate() {
                let message_code = self.next_branch_message_code()?;
                let created_at_ms = item.timestamp_ms.max(0) as u64;
                history_messages.push((
                    position,
                    fw::HistoryMessage {
                        annotations: Vec::new(),
                        requested_skills: Vec::new(),
                        id: message_code.clone(),
                        run_id,
                        step_id: None,
                        role: match item.role {
                            ChatMessageRole::User => fw::Role::User,
                            ChatMessageRole::Assistant => fw::Role::Assistant,
                        },
                        phase: None,
                        output_index: None,
                        provenance: None,
                        content: vec![fw::HistoryContentBlock::Text {
                            text: item.text.clone(),
                        }],
                        structured: None,
                        status: fw::HistoryStatus::Completed,
                        created_at_ms,
                    },
                ));
                conversation_messages.push(match item.role {
                    ChatMessageRole::User => fw::Message::user(&item.text),
                    ChatMessageRole::Assistant => fw::Message::assistant(&item.text),
                });
                let actor = if item.actor.trim().is_empty() {
                    actor_fallback.to_owned()
                } else {
                    item.actor.clone()
                };
                events.push(self.build_branch_message_event(
                    session_code,
                    run_id,
                    &message_code,
                    item,
                    &actor,
                    item.timestamp_ms,
                )?);
            }
            let span_end = conversation_messages.len();
            if span_end > span_start {
                turn_spans.push((run_id.to_string(), span_start as i64, span_end as i64));
            }
            last_managed_run = Some(fw::ManagedRun {
                id: run_id,
                session_id: session_code.to_owned(),
                execution_scope: "branch".to_owned(),
                conversation_branch: "main".to_owned(),
                parent_run_id: None,
                root_run_id: run_id,
                goal_id: None,
                kind: "CHAT".to_owned(),
                status: fw::ManagedRunStatus::Completed,
                result: None,
                error: None,
                started_at_ms: started_ms,
                finished_at_ms: Some(finished_ms),
                lease_until_ms: 0,
            });
        }

        Ok(PreparedBranch {
            history_runs,
            history_messages,
            conversation_messages,
            turn_spans,
            events,
            last_managed_run,
        })
    }

    fn next_branch_message_code(&self) -> Result<String, ChatError> {
        let id = self
            .id_provider
            .next_id()
            .map_err(|_| ChatError::StorageFailure)?
            .value();
        Ok(format!("MSG-{id}"))
    }

    fn build_branch_message_event(
        &self,
        session_code: &str,
        run_id: fw::RunId,
        message_code: &str,
        item: &BranchItem,
        actor: &str,
        timestamp_ms: i64,
    ) -> Result<fw::SessionEvent, ChatError> {
        let numeric_id = self
            .id_provider
            .next_id()
            .map_err(|_| ChatError::StorageFailure)?
            .value();
        let message = ChatMessage {
            annotations: Vec::new(),
            id: numeric_id,
            message_code: message_code.to_owned(),
            session_code: session_code.to_owned(),
            run_code: Some(run_id.to_string()),
            role: item.role,
            channel: item.channel,
            actor: actor.to_owned(),
            content: item.text.clone(),
            attachments: Vec::new(),
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            created_at: crate::shared::time::timestamp_from_millis(timestamp_ms),
            requested_skills: Vec::new(),
            artifacts: None,
        };
        let payload = serde_json::to_value(message).map_err(|_| ChatError::StorageFailure)?;
        let mut event = fw::SessionEvent::new(session_code, "tron.message", payload);
        event.run_id = Some(run_id);
        event.created_at_ms = timestamp_ms.max(0) as u64;
        Ok(event)
    }
}

fn history_to_source_message(
    message: fw::HistoryMessage,
    channel: ChatMessageChannel,
    actor_fallback: &str,
) -> Option<SourceMessage> {
    let role = match message.role {
        fw::Role::User => ChatMessageRole::User,
        fw::Role::Assistant => ChatMessageRole::Assistant,
        fw::Role::System | fw::Role::Tool => return None,
    };
    let text: String = message
        .content
        .iter()
        .filter_map(|block| match block {
            fw::HistoryContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let actor = message
        .provenance
        .as_ref()
        .and_then(|provenance| provenance.sender.display_name.as_deref())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| match role {
            ChatMessageRole::User => "User".to_owned(),
            ChatMessageRole::Assistant => actor_fallback.to_owned(),
        });
    Some(SourceMessage {
        id: message.id,
        run_code: Some(message.run_id.to_string()),
        role,
        channel,
        actor,
        text,
        timestamp_ms: i64::try_from(message.created_at_ms).unwrap_or(i64::MAX),
    })
}

fn chat_to_source_message(message: &ChatMessage) -> SourceMessage {
    SourceMessage {
        id: message.message_code.clone(),
        run_code: message.run_code.clone(),
        role: message.role,
        channel: message.channel,
        actor: message.actor.clone(),
        text: message.content.clone(),
        timestamp_ms: timestamp_to_millis(&message.created_at),
    }
}

fn resolve_history_anchor_from_event(
    history: &[SourceMessage],
    event_message: &ChatMessage,
) -> Option<usize> {
    let expected_text = event_message.content.trim();
    if let Some(run_code) = event_message.run_code.as_deref() {
        if let Some(index) = history.iter().rposition(|message| {
            message.role == event_message.role
                && message.run_code.as_deref() == Some(run_code)
                && message.text.trim() == expected_text
                && !expected_text.is_empty()
        }) {
            return Some(index);
        }
        if let Some(index) = history.iter().rposition(|message| {
            message.role == event_message.role
                && message.run_code.as_deref() == Some(run_code)
                && !message.text.trim().is_empty()
        }) {
            return Some(index);
        }
    }
    if expected_text.is_empty() {
        return None;
    }
    history.iter().rposition(|message| {
        message.role == event_message.role && message.text.trim() == expected_text
    })
}

/// Group copied bubbles into turns that start at every user prompt.
fn branch_turns(messages: &[SourceMessage]) -> Vec<BranchTurn> {
    let mut turns: Vec<BranchTurn> = Vec::new();
    for message in messages {
        let text = message.text.trim().to_owned();
        if text.is_empty() {
            continue;
        }
        let timestamp_ms = message.timestamp_ms;
        match message.role {
            ChatMessageRole::User => turns.push(BranchTurn {
                items: vec![BranchItem {
                    role: message.role,
                    channel: message.channel,
                    actor: message.actor.clone(),
                    text,
                    timestamp_ms,
                }],
                started_at_ms: timestamp_ms,
                finished_at_ms: timestamp_ms,
            }),
            ChatMessageRole::Assistant => {
                let Some(turn) = turns.last_mut() else {
                    continue;
                };
                if let Some(last) = turn
                    .items
                    .last_mut()
                    .filter(|item| item.role == ChatMessageRole::Assistant)
                {
                    last.text.push_str("\n\n");
                    last.text.push_str(&text);
                } else {
                    turn.items.push(BranchItem {
                        role: message.role,
                        channel: message.channel,
                        actor: message.actor.clone(),
                        text,
                        timestamp_ms,
                    });
                }
                turn.finished_at_ms = timestamp_ms;
            }
        }
    }
    turns
}

/// Strip a trailing branch index so branching a branch keeps one numbering run.
fn branch_title_base(title: &str) -> String {
    let trimmed = title.trim();
    let Some(open) = trimmed.rfind(" (") else {
        return trimmed.to_owned();
    };
    let Some(close) = trimmed.rfind(')') else {
        return trimmed.to_owned();
    };
    if close != trimmed.len() - 1 || open >= close {
        return trimmed.to_owned();
    }
    if !trimmed[open + 2..close]
        .chars()
        .all(|character| character.is_ascii_digit())
    {
        return trimmed.to_owned();
    }
    trimmed[..open].trim_end().to_owned()
}

fn branch_title_index(title: &str, base: &str) -> Option<u32> {
    let trimmed = title.trim();
    if trimmed == base {
        return Some(1);
    }
    let suffix = trimmed.strip_prefix(base)?.trim();
    let digits = suffix.strip_prefix('(')?.strip_suffix(')')?;
    digits.parse::<u32>().ok()
}
