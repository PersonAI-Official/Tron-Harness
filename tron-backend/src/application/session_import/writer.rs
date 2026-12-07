use std::{path::Path, sync::Arc};

use chrono::Utc;
use eliteforge_agent_core as fw;
use rusqlite::{OptionalExtension, params};
use serde_json::json;

use crate::{
    application::{
        agent::{AgentManagementService, FrameworkHost},
        directory::DirectoryService,
    },
    domain::{
        agent::ToolExecutionMode,
        chat::{ChatMessage, ChatMessageChannel, ChatMessageRole, ChatSessionSourceType},
        session_import::{
            DuplicatePolicy, ImportSourceKind, SessionImportError, WorkspaceMappingMode,
        },
    },
    shared::{id::SnowflakeIdProvider, time::timestamp_from_millis},
};

use super::service::WorkspaceMappingParam;

const MAIN_AGENT_CODE: &str = "main-agent";

#[derive(Debug, Clone)]
pub struct WriterTurn {
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub user_text: String,
    pub assistant_text: String,
}

#[derive(Debug, Clone)]
pub struct ImportSessionParams {
    pub provider: ImportSourceKind,
    pub external_session_id: String,
    pub external_workspace_key: Option<String>,
    pub workspace_code: String,
    pub mapping: WorkspaceMappingParam,
    pub user_code: Option<String>,
    pub title: String,
    pub original_cwd: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub turns: Vec<WriterTurn>,
    pub supports_external_binding: bool,
    pub duplicate_policy: DuplicatePolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportWriteOutcome {
    Succeeded {
        tron_session_code: String,
        tron_workspace_code: String,
        bound_agent_code: String,
        directory: Option<ImportedDirectory>,
    },
    Skipped {
        existing_tron_session_code: String,
        tron_workspace_code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedDirectory {
    pub code: String,
    pub name: String,
    pub path: String,
    pub created: bool,
}

#[derive(Clone)]
pub struct SessionImportWriter {
    framework_host: FrameworkHost,
    directories: DirectoryService,
    agent_management: AgentManagementService,
    id_provider: Arc<dyn SnowflakeIdProvider>,
}

impl SessionImportWriter {
    pub fn new(
        framework_host: FrameworkHost,
        directories: DirectoryService,
        agent_management: AgentManagementService,
        id_provider: Arc<dyn SnowflakeIdProvider>,
    ) -> Self {
        Self {
            framework_host,
            directories,
            agent_management,
            id_provider,
        }
    }

    pub async fn import_session(
        &self,
        params: ImportSessionParams,
    ) -> Result<ImportWriteOutcome, SessionImportError> {
        if params.turns.is_empty() {
            return Err(SessionImportError::SessionNotFound(
                params.external_session_id,
            ));
        }

        let db = self
            .framework_host
            .shared_database()
            .await
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;

        let link_id = self
            .id_provider
            .next_id()
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?
            .value();

        let created_at_ms_u64 = params.created_at_ms.max(0) as u64;
        let updated_at_ms_u64 = params.updated_at_ms.max(params.created_at_ms).max(0) as u64;
        let now_ms = Utc::now().timestamp_millis();

        let mut session_record = fw::SessionRecord::new(&params.title);
        session_record.created_at_ms = created_at_ms_u64;
        session_record.updated_at_ms = updated_at_ms_u64;
        let session_code = session_record.id.clone();

        let framework = self
            .framework_host
            .storage_framework()
            .await
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;
        let sessions = framework
            .sessions()
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;

        let import_origin_json = json!({
            "provider": params.provider.as_str(),
            "externalSessionId": params.external_session_id,
            "originalCwd": params.original_cwd,
            "importedAtMs": now_ms,
        });

        let adapter_code = params.provider.runtime_adapter_code();

        let session_code_for_db = session_code.clone();
        let workspace_code_for_db = params.workspace_code.clone();
        let provider_for_db = params.provider.as_str().to_owned();
        let ext_id_for_db = params.external_session_id.clone();
        let ext_ws_key_for_db = params.external_workspace_key.clone();
        let orig_cwd_for_db = params.original_cwd.clone();
        let source_updated_at_ms = params.updated_at_ms;
        let source_turn_count = params.turns.len() as i64;
        let ext_id_for_ctx = params.external_session_id.clone();

        let candidate_agent = params.provider.system_agent_code();
        let external_available = self
            .agent_management
            .resolve_workspace_agent_runtime(&params.workspace_code, Some(candidate_agent))
            .is_ok_and(|agent| agent.command_name.is_some());

        db.transaction(async {
                if params.duplicate_policy == DuplicatePolicy::Skip
                    && let Some((session_code, workspace_code)) =
                        Self::find_import(&db, params.provider, &params.external_session_id).await?
                {
                    return Ok(ImportWriteOutcome::Skipped {
                        existing_tron_session_code: session_code,
                        tron_workspace_code: workspace_code,
                    });
                }

                let active_workspace_code = params.workspace_code.clone();
                let active = db.call_read(move |connection| connection.query_row(
                    "SELECT EXISTS(SELECT 1 FROM workspaces WHERE workspace_code=?1 AND status='active')",
                    [active_workspace_code], |row| row.get::<_, bool>(0),
                )).await.map_err(|error| fw::StateError::Backend(error.to_string()))?;
                if !active {
                    return Err(fw::StateError::Invalid("session scope is unavailable".into()));
                }
                let directory = self.resolve_directory(&params.workspace_code, &params.mapping)?;
                let directory_code = directory.as_ref().map(|directory| directory.code.as_str());
                let bind_external = params.supports_external_binding
                    && external_available
                    && directory.as_ref().is_some_and(|directory| {
                        params.original_cwd.as_deref()
                            .and_then(super::providers::normalize_path)
                            == super::providers::normalize_path(&directory.path)
                    });
                let bound_agent_code = if external_available { candidate_agent } else { MAIN_AGENT_CODE };
                let external_context_key = format!("tron.external/{adapter_code}/{bound_agent_code}");
                let cursor_context_key = format!("tron.external-cursor/{adapter_code}/{bound_agent_code}");
                let prepared = self.prepare_turns(&session_code, bound_agent_code, &params.turns)
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?;

                let link_json = json!({
                    "execution_mode": ToolExecutionMode::default(),
                    "id": link_id,
                    "workspace_code": params.workspace_code,
                    "project_code": null,
                    "directory_code": directory_code,
                    "working_directory_code": directory_code,
                    "user_code": params.user_code,
                    "task_code": null,
                    "source_type": ChatSessionSourceType::Manual,
                    "source_code": null,
                    "agent_code": bound_agent_code,
                }).to_string();
                sessions.create(session_record).await?;
                sessions
                    .write_context(&session_code, "tron.import-origin", None, import_origin_json)
                    .await?;
                if bind_external {
                    sessions
                        .write_context(
                            &session_code,
                            "tron.external-reference",
                            None,
                            json!({ "sessionId": ext_id_for_ctx }),
                        )
                        .await?;
                    sessions
                        .write_context(
                            &session_code,
                            &external_context_key,
                            None,
                            json!(ext_id_for_ctx),
                        )
                        .await?;
                    if let Some(run) = &prepared.last_managed_run {
                        sessions
                            .write_context(
                                &session_code,
                                &cursor_context_key,
                                None,
                                json!({ "syncedRunId": run.id.to_string(), "syncedTurnCount": source_turn_count, "sessionId": ext_id_for_ctx }),
                            )
                            .await?;
                    }
                }
                Self::sync_conversation_and_spans(
                    &framework, &db, &session_code, &prepared.conversation_messages, prepared.turn_spans,
                )
                .await?;

                let history_runs = prepared.history_runs;
                let history_messages = prepared.history_messages;
                let last_managed_run = prepared.last_managed_run;
                for event in prepared.events {
                    sessions.store.append_event(event).await?;
                }
                db.call(move |c| {
                    for run in &history_runs {
                        let run_json = serde_json::to_string(run).map_err(|e| {
                            rusqlite::Error::ToSqlConversionFailure(Box::new(e))
                        })?;
                        c.execute(
                            "INSERT INTO ef_history_runs(id,session_id,owner_session_id,root_run_id,active,record)
                             VALUES (?1,?2,?3,?4,0,?5)",
                            params![
                                run.id.to_string(),
                                run.session_id,
                                run.session_id,
                                run.root_run_id.to_string(),
                                run_json
                            ],
                        )?;
                    }
                    for (pos, msg) in &history_messages {
                        let msg_json = serde_json::to_string(msg).map_err(|e| {
                            rusqlite::Error::ToSqlConversionFailure(Box::new(e))
                        })?;
                        c.execute(
                            "INSERT INTO ef_history_messages(id,run_id,session_id,position,record)
                             VALUES (?1,?2,?3,?4,?5)",
                            params![
                                msg.id,
                                msg.run_id.to_string(),
                                session_code_for_db,
                                *pos as i64,
                                msg_json
                            ],
                        )?;
                    }
                    c.execute(
                        "INSERT INTO ef_history_versions(session_id, version) VALUES (?1, ?2)
                         ON CONFLICT(session_id) DO UPDATE SET version = excluded.version",
                        params![session_code_for_db, fw::RunId::new_v4().to_string()],
                    )?;
                    if let Some(ref managed_run) = last_managed_run {
                        let managed_json = serde_json::to_string(managed_run).map_err(|e| {
                            rusqlite::Error::ToSqlConversionFailure(Box::new(e))
                        })?;
                        c.execute(
                            "INSERT INTO ef_runs(id,session_id,owner_session_id,scope,status,lease_until,record)
                             VALUES (?1,?2,?3,?4,'COMPLETED',0,?5)",
                            params![
                                managed_run.id.to_string(),
                                managed_run.session_id,
                                managed_run.session_id,
                                managed_run.execution_scope,
                                managed_json
                            ],
                        )?;
                    }
                    c.execute(
                        "UPDATE ef_sessions
                         SET record = json_set(record, '$.created_at_ms', ?2, '$.updated_at_ms', ?3)
                         WHERE id = ?1",
                        params![
                            session_code_for_db,
                            created_at_ms_u64 as i64,
                            updated_at_ms_u64 as i64
                        ],
                    )?;
                    c.execute(
                        "INSERT INTO workspace_session_links(session_id,workspace_code,business_json)
                         VALUES(?1,?2,?3)",
                        params![session_code_for_db, workspace_code_for_db, link_json],
                    )?;
                    c.execute(
                        "INSERT INTO external_session_imports(
                            provider, external_session_id, tron_session_code,
                            external_workspace_key, tron_workspace_code, original_cwd,
                            source_updated_at_ms, source_turn_count, imported_at_ms
                        ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
                         ON CONFLICT(provider, external_session_id) DO UPDATE SET
                            tron_session_code=excluded.tron_session_code,
                            external_workspace_key=excluded.external_workspace_key,
                            tron_workspace_code=excluded.tron_workspace_code,
                            original_cwd=excluded.original_cwd,
                            source_updated_at_ms=excluded.source_updated_at_ms,
                            source_turn_count=excluded.source_turn_count,
                            imported_at_ms=excluded.imported_at_ms",
                        params![
                            provider_for_db,
                            ext_id_for_db,
                            session_code_for_db,
                            ext_ws_key_for_db,
                            workspace_code_for_db,
                            orig_cwd_for_db,
                            source_updated_at_ms,
                            source_turn_count,
                            now_ms
                        ],
                    )?;
                    Ok::<_, rusqlite::Error>(())
                })
                .await
                .map_err(|e| fw::StateError::Backend(e.to_string()))?;
                Ok(ImportWriteOutcome::Succeeded {
                    tron_session_code: session_code,
                    tron_workspace_code: params.workspace_code,
                    bound_agent_code: bound_agent_code.to_owned(),
                    directory,
                })
            })
            .await
            .map_err(|error| SessionImportError::StorageFailure(error.to_string()))
    }

    pub(super) async fn find_import(
        db: &eliteforge_agent_official_plugin_storage_local::SqliteDatabase,
        provider: ImportSourceKind,
        external_id: &str,
    ) -> Result<Option<(String, String)>, fw::StateError> {
        let provider = provider.as_str();
        let external_id = external_id.to_owned();
        db.call_read(move |connection| {
            connection
                .query_row(
                    "SELECT i.tron_session_code, l.workspace_code
                 FROM external_session_imports i
                 JOIN workspace_session_links l ON l.session_id=i.tron_session_code
                 WHERE i.provider=?1 AND i.external_session_id=?2",
                    params![provider, external_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
        })
        .await
        .map_err(|error| fw::StateError::Backend(error.to_string()))
    }

    fn resolve_directory(
        &self,
        workspace_code: &str,
        mapping: &WorkspaceMappingParam,
    ) -> Result<Option<ImportedDirectory>, fw::StateError> {
        let storage_error = |error: crate::domain::directory::DirectoryError| {
            fw::StateError::Backend(format!("directory resolution failed: {error:?}"))
        };
        match mapping.mode {
            WorkspaceMappingMode::QuickChat => Ok(None),
            WorkspaceMappingMode::Existing => {
                let code = mapping
                    .target_directory_code
                    .as_deref()
                    .map(str::trim)
                    .ok_or_else(|| fw::StateError::Invalid("target directory is missing".into()))?;
                let directory = self
                    .directories
                    .resolve(workspace_code, code)
                    .map_err(storage_error)?;
                if directory.execution_host != "server"
                    || !Path::new(&directory.canonical_path).is_dir()
                {
                    return Err(fw::StateError::Invalid(
                        "target directory is unavailable".into(),
                    ));
                }
                Ok(Some(ImportedDirectory {
                    code: directory.directory_code,
                    name: directory.display_name,
                    path: directory.canonical_path,
                    created: false,
                }))
            }
            WorkspaceMappingMode::Create => {
                let path =
                    mapping.path.as_deref().map(str::trim).ok_or_else(|| {
                        fw::StateError::Invalid("source directory is missing".into())
                    })?;
                let path = crate::shared::path::canonicalize(path)
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?;
                let canonical = path
                    .to_str()
                    .ok_or_else(|| fw::StateError::Invalid("source directory is invalid".into()))?;
                if let Some(existing) = self
                    .directories
                    .list(workspace_code)
                    .map_err(storage_error)?
                    .into_iter()
                    .find(|directory| {
                        directory.execution_host == "server" && directory.path == canonical
                    })
                {
                    if !existing.available {
                        return Err(fw::StateError::Invalid(
                            "target directory is unavailable".into(),
                        ));
                    }
                    return Ok(Some(ImportedDirectory {
                        code: existing.directory_code,
                        name: existing.name,
                        path: existing.path,
                        created: false,
                    }));
                }
                let directory = self
                    .directories
                    .register_with_name(workspace_code, canonical, mapping.name.as_deref())
                    .map_err(storage_error)?;
                Ok(Some(ImportedDirectory {
                    code: directory.directory_code,
                    name: directory.name,
                    path: directory.path,
                    created: true,
                }))
            }
        }
    }

    fn prepare_turns(
        &self,
        session_code: &str,
        bound_agent_code: &str,
        turns: &[WriterTurn],
    ) -> Result<PreparedTurns, SessionImportError> {
        let mut history_runs = Vec::with_capacity(turns.len());
        let mut history_messages = Vec::with_capacity(turns.len() * 2);
        let mut conversation_messages = Vec::with_capacity(turns.len() * 2);
        let mut turn_spans = Vec::with_capacity(turns.len());
        let mut events = Vec::with_capacity(turns.len() * 2);
        let mut last_managed_run = None;

        for turn in turns {
            let run_id = fw::RunId::new_v4();
            let started_ms = turn.started_at_ms.max(0) as u64;
            let finished_ms = turn.finished_at_ms.max(turn.started_at_ms).max(0) as u64;
            let run_id_str = run_id.to_string();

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
            let mut pos = 0usize;

            if !turn.user_text.trim().is_empty() {
                let msg_id = self.next_message_code()?;
                history_messages.push((
                    pos,
                    fw::HistoryMessage {
                        annotations: Vec::new(),
                        requested_skills: Vec::new(),
                        id: msg_id.clone(),
                        run_id,
                        step_id: None,
                        role: fw::Role::User,
                        phase: None,
                        output_index: None,
                        provenance: None,
                        content: vec![fw::HistoryContentBlock::Text {
                            text: turn.user_text.clone(),
                        }],
                        structured: None,
                        status: fw::HistoryStatus::Completed,
                        created_at_ms: started_ms,
                    },
                ));
                pos += 1;

                conversation_messages.push(fw::Message::user(&turn.user_text));
                events.push(self.build_tron_message_event(
                    session_code,
                    run_id,
                    &msg_id,
                    ChatMessageRole::User,
                    "user",
                    &turn.user_text,
                    turn.started_at_ms,
                )?);
            }

            if !turn.assistant_text.trim().is_empty() {
                let msg_id = self.next_message_code()?;
                history_messages.push((
                    pos,
                    fw::HistoryMessage {
                        annotations: Vec::new(),
                        requested_skills: Vec::new(),
                        id: msg_id.clone(),
                        run_id,
                        step_id: None,
                        role: fw::Role::Assistant,
                        phase: None,
                        output_index: None,
                        provenance: None,
                        content: vec![fw::HistoryContentBlock::Text {
                            text: turn.assistant_text.clone(),
                        }],
                        structured: None,
                        status: fw::HistoryStatus::Completed,
                        created_at_ms: finished_ms,
                    },
                ));

                conversation_messages.push(fw::Message::assistant(&turn.assistant_text));
                events.push(self.build_tron_message_event(
                    session_code,
                    run_id,
                    &msg_id,
                    ChatMessageRole::Assistant,
                    bound_agent_code,
                    &turn.assistant_text,
                    turn.finished_at_ms.max(turn.started_at_ms),
                )?);
            }

            let span_end = conversation_messages.len();
            if span_end > span_start {
                turn_spans.push((run_id_str, span_start as i64, span_end as i64));
            }

            last_managed_run = Some(fw::ManagedRun {
                id: run_id,
                session_id: session_code.to_owned(),
                execution_scope: "import".to_owned(),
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

        Ok(PreparedTurns {
            history_runs,
            history_messages,
            conversation_messages,
            turn_spans,
            events,
            last_managed_run,
        })
    }

    fn next_message_code(&self) -> Result<String, SessionImportError> {
        let id = self
            .id_provider
            .next_id()
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?
            .value();
        Ok(format!("MSG-{id}"))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_tron_message_event(
        &self,
        session_code: &str,
        run_id: fw::RunId,
        message_code: &str,
        role: ChatMessageRole,
        actor: &str,
        content: &str,
        timestamp_ms: i64,
    ) -> Result<fw::SessionEvent, SessionImportError> {
        let numeric_id = self
            .id_provider
            .next_id()
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?
            .value();
        let chat_message = ChatMessage {
            annotations: Vec::new(),
            id: numeric_id,
            message_code: message_code.to_owned(),
            session_code: session_code.to_owned(),
            run_code: Some(run_id.to_string()),
            role,
            channel: ChatMessageChannel::MainAgent,
            actor: actor.to_owned(),
            content: content.to_owned(),
            attachments: Vec::new(),
            input_tokens: None,
            output_tokens: None,
            total_tokens: None,
            created_at: timestamp_from_millis(timestamp_ms),
            requested_skills: Vec::new(),
            artifacts: None,
        };
        let payload = serde_json::to_value(chat_message)
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;
        let mut event = fw::SessionEvent::new(session_code, "tron.message", payload);
        event.run_id = Some(run_id);
        event.created_at_ms = timestamp_ms.max(0) as u64;
        Ok(event)
    }

    async fn sync_conversation_and_spans(
        framework: &eliteforge_agent_framework::Framework,
        db: &eliteforge_agent_official_plugin_storage_local::SqliteDatabase,
        session_code: &str,
        messages: &[fw::Message],
        turn_spans: Vec<(String, i64, i64)>,
    ) -> Result<(), fw::StateError> {
        let services = framework
            .services()
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
        let conversations = services
            .get::<fw::ConversationStoreService>()
            .ok_or_else(|| {
                fw::StateError::Backend("ConversationStoreService unavailable".into())
            })?;
        let mut lease = conversations
            .0
            .open_branch(&fw::ConversationKey::new(session_code))
            .await
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
        let snapshot = lease
            .snapshot()
            .await
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
        if let Err(error) = lease.append_at(snapshot.revision, messages).await {
            let _ = lease.finish(fw::ConversationOutcome::Failed).await;
            return Err(fw::StateError::Backend(error.to_string()));
        }
        lease
            .finish(fw::ConversationOutcome::Completed)
            .await
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;

        let session_id = session_code.to_owned();
        db.call(move |connection| {
            for (run_id, start, end) in turn_spans {
                connection.execute(
                    "INSERT INTO ef_history_transcript_spans(run_id,session_id,branch,generation,start,end)
                     VALUES (?1,?2,'main',?3,?4,?5)",
                    params![run_id, session_id, snapshot.generation, start, end],
                )?;
            }
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .map_err(|error| fw::StateError::Backend(error.to_string()))?;

        Ok(())
    }
}

struct PreparedTurns {
    history_runs: Vec<fw::HistoryRun>,
    history_messages: Vec<(usize, fw::HistoryMessage)>,
    conversation_messages: Vec<fw::Message>,
    turn_spans: Vec<(String, i64, i64)>,
    events: Vec<fw::SessionEvent>,
    last_managed_run: Option<fw::ManagedRun>,
}
