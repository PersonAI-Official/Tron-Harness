use eliteforge_agent_core as fw;
use std::collections::HashMap;

/// New identities of every copied record of one run that another record of
/// that run references. Message identities span runs, so they live apart.
#[derive(Default)]
struct Rekey {
    step: HashMap<String, String>,
    tool: HashMap<fw::RunId, fw::RunId>,
}

/// A run with its re-keyed records, ready for one history import.
struct CopiedRun {
    run: fw::HistoryRun,
    records: fw::RunRecords,
}

impl ChatService {
    /// Copy one conversation's history into a new session up to and including
    /// `anchor_message_code`, so the host can keep talking in the branched
    /// context. Records keep their original roles, actors, timestamps, tool
    /// calls and answers under new identities; delivered files are not replayed
    /// because their resource identities belong to the source.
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
        if source
            .source_code
            .as_deref()
            .is_some_and(|code| code.starts_with("__assistant:") || code.starts_with("__knowledge:"))
        {
            return Err(ChatError::WorkspaceForbidden);
        }
        let copy = self
            .copy_history_to_anchor(&source.session_code, anchor_message_code)
            .await?;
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
        // The link and the imported history commit together; a failed copy
        // never leaves an empty placeholder session behind.
        let host = self.framework_host().ok_or(ChatError::StorageFailure)?;
        let db = host
            .shared_database()
            .await
            .map_err(|_| ChatError::StorageFailure)?;
        let inner = tokio::sync::Mutex::new(None);
        let outcome = {
            let inner = &inner;
            db.transaction(async {
                // The creation runs as a future on this task so it joins the
                // ambient transaction; a blocking helper would deadlock on
                // the write gate this transaction already holds.
                let created = {
                    let mut repository = self.repository();
                    repository.create_session_future(session.clone())
                };
                if let Err(error) = created.await {
                    *inner.lock().await = Some(error);
                    return Err(fw::StateError::Backend("branched session link failed".into()));
                }
                if let Err(error) = self.write_branch_history(&session, copy).await {
                    *inner.lock().await = Some(error);
                    return Err(fw::StateError::Backend("branched history import failed".into()));
                }
                let copied_plan =
                    crate::adapters::outbound::persistence::sqlite::SqliteChatRepository::copy_session_plan_record_in_transaction(
                        &host,
                        &source.session_code,
                        &session.session_code,
                        &format!("plan_{}", fw::RunId::new_v4()),
                    )
                    .await;
                match copied_plan {
                    Ok(Some(_)) => {
                        if let Err(error) = host.copy_session_plan_file(
                            source.user_code.as_deref(),
                            &source.session_code,
                            session.user_code.as_deref(),
                            &session.session_code,
                        ) {
                            tracing::warn!(
                                source_session_code = %source.session_code,
                                branched_session_code = %session.session_code,
                                %error,
                                "failed to copy session plan file"
                            );
                            return Err(fw::StateError::Backend(
                                "branched session plan file copy failed".into(),
                            ));
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        tracing::warn!(
                            source_session_code = %source.session_code,
                            branched_session_code = %session.session_code,
                            %error,
                            "failed to copy session plan record"
                        );
                        return Err(fw::StateError::Backend(
                            "branched session plan record copy failed".into(),
                        ));
                    }
                }
                Ok(())
            })
            .await
        };
        if let Some(error) = inner.into_inner() {
            tracing::warn!(
                source_session_code,
                branched_session_code = %session.session_code,
                %error,
                "failed to persist branched chat history"
            );
            return Err(error);
        }
        outcome.map_err(|_| ChatError::StorageFailure)?;
        self.repository().get_session(&session.session_code)
    }

    /// Every page of a session's history, oldest page first.
    async fn history_pages(
        &self,
        session_code: &str,
    ) -> Result<Vec<fw::SessionHistory>, ChatError> {
        let Some(host) = self.framework_host() else {
            return Ok(Vec::new());
        };
        let history = host
            .storage_framework()
            .await
            .map_err(|_| ChatError::StorageFailure)?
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
                        pages.push(page);
                        cursor = pages.last().map(|page| page.next_cursor.clone()).unwrap_or_default();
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
                pages.reverse();
                return Ok(pages);
            }
        }

        Err(ChatError::StorageFailure)
    }

    /// The runs up to the one holding `anchor_message_code`, copied under new
    /// identities for the branched session. Pages are ordered by persisted turn
    /// and message position; nothing after the anchor is copied.
    async fn copy_history_to_anchor(
        &self,
        source_session_code: &str,
        anchor_message_code: &str,
    ) -> Result<Vec<CopiedRun>, ChatError> {
        let Some(host) = self.framework_host() else {
            return Err(ChatError::MessageNotFound);
        };
        let history = host
            .storage_framework()
            .await
            .map_err(|_| ChatError::StorageFailure)?
            .history()
            .map_err(|_| ChatError::StorageFailure)?;
        let pages = self.history_pages(source_session_code).await?;
        let anchor_run = pages.iter().find_map(|page| {
            page.records
                .messages
                .iter()
                .find(|message| message.id == anchor_message_code)
                .map(|message| message.run_id)
        });
        let Some(anchor_run) = anchor_run else {
            return Err(ChatError::MessageNotFound);
        };
        let mut copies = Vec::new();
        // Message identities are shared across runs: a message may annotate
        // an earlier run's message, and the import rejects foreign references.
        let mut message_rekey = HashMap::new();
        for run in pages.iter().flat_map(|page| page.runs.iter()) {
            let source = history
                .run_records(run.id)
                .await
                .map_err(|_| ChatError::StorageFailure)?;
            let reached_anchor = run.id == anchor_run;
            // Within the anchor run, stop after the anchor message itself.
            let cut = reached_anchor
                .then(|| source.messages.iter().position(|message| message.id() == anchor_message_code))
                .flatten();
            if let Some(copied) = copy_run(run, &source, cut, &mut message_rekey) {
                copies.push(copied);
            }
            if reached_anchor {
                break;
            }
        }
        Ok(copies)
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

    /// One Framework history import stores every copied run and record of the
    /// new session; its messages enter the model context in their copy order.
    async fn write_branch_history(
        &self,
        session: &ChatSession,
        copies: Vec<CopiedRun>,
    ) -> Result<(), ChatError> {
        if copies.is_empty() {
            return Ok(());
        }
        let host = self.framework_host().ok_or(ChatError::StorageFailure)?;
        let framework = host
            .storage_framework()
            .await
            .map_err(|_| ChatError::StorageFailure)?;
        let mut record = fw::SessionRecord::new(&session.title);
        record.id = session.session_code.clone();
        record.status = fw::SessionStatus::Active;
        let (runs, records) = merge_copies(&session.session_code, copies);
        framework
            .history()
            .map_err(|_| ChatError::StorageFailure)?
            .import_history(record, runs, records)
            .await
            .map_err(|error| match error {
                fw::StateError::NotFound => ChatError::SessionNotFound,
                fw::StateError::Busy => ChatError::SessionRunActive,
                _ => ChatError::StorageFailure,
            })
    }
}

/// Copy one source run; `cut` limits the anchor run to its messages up to that
/// index. `message_rekey` maps every copied message of the branch, across
/// runs, to its new identity so annotations keep pointing at the message they
/// comment on. Returns `None` when the run keeps no message.
fn copy_run(
    run: &fw::HistoryRun,
    source: &fw::RunRecords,
    cut: Option<usize>,
    message_rekey: &mut HashMap<String, String>,
) -> Option<CopiedRun> {
    let run_id = fw::RunId::new_v4();
    let mut rekey = Rekey::default();
    let mut steps = Vec::new();
    for step in &source.steps {
        // Context maintenance steps belong to the source run's window only.
        if step.name == fw::CONTEXT_COMPACTION_STEP {
            continue;
        }
        let id = fw::RunId::new_v4().to_string();
        rekey.step.insert(step.id.clone(), id.clone());
        steps.push(fw::HistoryStep {
            id,
            run_id,
            sequence: step.sequence,
            attempt: step.attempt,
            name: step.name.clone(),
            model: step.model.clone(),
            status: step.status,
            usage: step.usage.clone(),
            started_at_ms: step.started_at_ms,
            finished_at_ms: step.finished_at_ms,
            detail: step.detail.clone(),
        });
    }
    let mut messages = Vec::new();
    for message in source.messages.iter().take(cut.map_or(usize::MAX, |index| index + 1)) {
        let id = fw::RunId::new_v4().to_string();
        message_rekey.insert(message.id().to_owned(), id.clone());
        messages.push((message, id));
    }
    // Top-level calls are copied with the message that issued them only when
    // a committed model result exists (an interrupted call would leave the
    // carrier with unpaired calls); their batch children carry no result of
    // their own and follow the parent. Two passes: stored order does not
    // promise a parent before its children, so every parent is re-keyed
    // before any child looks it up.
    let mut calls = Vec::new();
    for call in source
        .tool_calls
        .iter()
        .filter(|call| call.record.batch.is_none())
    {
        if !message_rekey.contains_key(&call.record.message_id) || call.model_result.is_none() {
            continue;
        }
        let id = fw::RunId::new_v4();
        rekey.tool.insert(call.record.id, id);
        calls.push((call, id));
    }
    for call in source
        .tool_calls
        .iter()
        .filter(|call| call.record.batch.is_some())
    {
        let parent_kept = call
            .record
            .batch
            .as_ref()
            .is_some_and(|batch| rekey.tool.contains_key(&batch.parent_invocation_id));
        if !message_rekey.contains_key(&call.record.message_id) || !parent_kept {
            continue;
        }
        let id = fw::RunId::new_v4();
        rekey.tool.insert(call.record.id, id);
        calls.push((call, id));
    }
    // Only steps the copied messages and calls still reference survive the
    // cut, compared through their re-keyed identities.
    let kept_steps: std::collections::HashSet<String> = messages
        .iter()
        .filter_map(|(message, _)| message.history.step_id.as_deref())
        .chain(calls.iter().map(|(call, _)| call.record.step_id.as_str()))
        .filter_map(|step| rekey.step.get(step))
        .cloned()
        .collect();
    steps.retain(|step| kept_steps.contains(&step.id));
    let mut records = fw::RunRecords {
        steps,
        messages: Vec::with_capacity(messages.len()),
        tool_calls: calls
            .iter()
            .map(|(call, id)| rekeyed_call(call, *id, run_id, &rekey, message_rekey))
            .collect(),
        // Answered interactions are history; a pending one belongs to a live
        // run and would hang on this completed copy forever.
        interactions: source
            .interactions
            .iter()
            .filter(|interaction| {
                interaction.response.is_some()
                    && match interaction.invocation_id {
                        Some(invocation) => rekey.tool.contains_key(&invocation),
                        None => cut.is_none(),
                    }
            })
            .map(|interaction| fw::HistoryInteraction {
                id: fw::RunId::new_v4(),
                run_id,
                invocation_id: interaction
                    .invocation_id
                    .and_then(|invocation| rekey.tool.get(&invocation).copied()),
                prompt: interaction.prompt.clone(),
                response_schema: interaction.response_schema.clone(),
                presentation: interaction.presentation.clone(),
                response: interaction.response.clone(),
                response_provenance: interaction.response_provenance.clone(),
                expires_at_ms: interaction.expires_at_ms,
            })
            .collect(),
    };
    for (message, id) in &messages {
        let mut history = message.history.clone();
        history.id = id.clone();
        history.run_id = run_id;
        history.step_id = history
            .step_id
            .as_deref()
            .and_then(|step| rekey.step.get(step))
            .cloned();
        // Annotations comment on messages of this session: point them at the
        // copied identity and drop those whose message is outside the branch.
        history
            .annotations
            .retain_mut(|annotation| rekey_annotation(annotation, message_rekey));
        let mut context = message.context.clone();
        context.output_group_id = history.step_id.clone();
        context
            .annotations
            .retain_mut(|annotation| rekey_annotation(annotation, message_rekey));
        // Every provider call on this message must have been copied with a
        // committed model result under a new identity; otherwise the message
        // keeps its text only, so the transcript never has unpaired calls.
        let paired = context
            .tool_calls
            .iter()
            .all(|call| rekey.tool.contains_key(&call.invocation_id));
        if !paired {
            context.tool_calls.clear();
        }
        // The provider-visible calls follow their re-keyed invocation identities.
        for call in &mut context.tool_calls {
            call.invocation_id = rekey.tool.get(&call.invocation_id).copied().unwrap_or(call.invocation_id);
        }
        records.messages.push(fw::RunMessage {
            history,
            context,
            // The source flag is authoritative: hidden (failed) segments stay hidden.
            in_model_context: message.in_model_context,
        });
    }
    if records.messages.is_empty() {
        return None;
    }
    Some(CopiedRun {
        run: fw::HistoryRun {
            id: run_id,
            session_id: String::new(),
            parent_run_id: None,
            root_run_id: run_id,
            status: fw::HistoryStatus::Completed,
            started_at_ms: run.started_at_ms,
            finished_at_ms: run.finished_at_ms.or(Some(run.started_at_ms)),
            error: None,
        },
        records,
    })
}

/// A copied tool call under its new identity; its model result is unchanged.
fn rekeyed_call(
    call: &fw::RunToolCall,
    id: fw::RunId,
    run_id: fw::RunId,
    rekey: &Rekey,
    message_rekey: &HashMap<String, String>,
) -> fw::RunToolCall {
    let mut record = call.record.clone();
    record.id = id;
    record.run_id = run_id;
    record.step_id = rekey
        .step
        .get(&record.step_id)
        .cloned()
        .unwrap_or_default();
    record.message_id = message_rekey
        .get(&record.message_id)
        .cloned()
        .unwrap_or_default();
    if let Some(batch) = record.batch.as_mut() {
        batch.invocation_id = rekey
            .tool
            .get(&batch.invocation_id)
            .copied()
            .unwrap_or_default();
        batch.parent_invocation_id = rekey
            .tool
            .get(&batch.parent_invocation_id)
            .copied()
            .unwrap_or_default();
    }
    fw::RunToolCall {
        record,
        model_result: call.model_result.clone(),
    }
}

/// Point an annotation at the copied identity of the message it comments on;
/// `false` when that message was not copied into the branch.
fn rekey_annotation(
    annotation: &mut fw::MessageAnnotation,
    message_rekey: &HashMap<String, String>,
) -> bool {
    match message_rekey.get(&annotation.message_id) {
        Some(id) => {
            annotation.message_id = id.clone();
            true
        }
        None => false,
    }
}

/// Every copied run and record of the new session in copy order.
fn merge_copies(session_code: &str, copies: Vec<CopiedRun>) -> (Vec<fw::HistoryRun>, fw::RunRecords) {
    let mut records = fw::RunRecords::default();
    let runs = copies
        .into_iter()
        .map(|copied| {
            let mut run = copied.run;
            run.session_id = session_code.to_owned();
            records.steps.extend(copied.records.steps);
            records.messages.extend(copied.records.messages);
            records.tool_calls.extend(copied.records.tool_calls);
            records.interactions.extend(copied.records.interactions);
            run
        })
        .collect();
    (runs, records)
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
