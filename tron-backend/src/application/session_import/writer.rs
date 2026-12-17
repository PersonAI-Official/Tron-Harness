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
        chat::ChatSessionSourceType,
        session_import::{
            DuplicatePolicy, ImportSourceKind, SessionImportError, WorkspaceMappingMode,
        },
    },
    shared::id::SnowflakeIdProvider,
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

/// The imported history of one session: terminal runs and their records, written
/// with one Framework history import.
struct PreparedTurns {
    runs: Vec<fw::HistoryRun>,
    records: fw::RunRecords,
    /// The newest turn, used as the external resumption cursor.
    last_run: Option<fw::RunId>,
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

        // The history import creates the session with the source timestamps.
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
        let history = framework
            .history()
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;

        let import_origin_json = json!({
            "provider": params.provider.as_str(),
            "externalSessionId": params.external_session_id,
            "originalCwd": params.original_cwd,
            "importedAtMs": now_ms,
        });

        let adapter_code = params.provider.runtime_adapter_code();

        let workspace_code_for_db = params.workspace_code.clone();
        let provider_for_db = params.provider.as_str().to_owned();
        let ext_id_for_db = params.external_session_id.clone();
        let ext_ws_key_for_db = params.external_workspace_key.clone();
        let orig_cwd_for_db = params.original_cwd.clone();
        let source_updated_at_ms = params.updated_at_ms;
        let source_turn_count = params.turns.len() as i64;
        let ext_id_for_ctx = params.external_session_id.clone();
        let session_code_for_db = session_code.clone();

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
                let prepared = self.prepare_turns(&session_code, &params.turns);

                // One Framework write stores the session, its runs and every record;
                // the messages enter the model context in turn order.
                history
                    .import_history(session_record, prepared.runs, prepared.records)
                    .await?;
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
                    if let Some(run) = &prepared.last_run {
                        sessions
                            .write_context(
                                &session_code,
                                &cursor_context_key,
                                None,
                                json!({ "syncedRunId": run.to_string(), "syncedTurnCount": source_turn_count, "sessionId": ext_id_for_ctx }),
                            )
                            .await?;
                    }
                }

                let link_id = link_id;
                let link_workspace = params.workspace_code.clone();
                let link_user_code = params.user_code.clone();
                let link_directory_code = directory_code.map(str::to_owned);
                let link_agent_code = bound_agent_code.to_owned();
                db.call(move |c| {
                    c.execute(
                        "INSERT INTO workspace_session_links(session_id,link_id,workspace_code,project_code,directory_code,working_directory_code,user_code,task_code,source_type,source_code,agent_code,execution_mode,plan_mode,created_at,updated_at)
                         VALUES (?1,?2,?3,NULL,?4,?4,?5,NULL,?6,NULL,?7,?8,0,?9,?9)",
                        params![
                            session_code_for_db,
                            link_id,
                            link_workspace,
                            link_directory_code,
                            link_user_code,
                            serde_json::to_value(ChatSessionSourceType::Manual).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
                            link_agent_code,
                            serde_json::to_value(ToolExecutionMode::default()).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default(),
                            now_ms,
                        ],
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

    /// One completed run per imported turn, carrying a user and an assistant
    /// message that are both the public projection and the model context.
    fn prepare_turns(&self, session_code: &str, turns: &[WriterTurn]) -> PreparedTurns {
        let mut runs = Vec::with_capacity(turns.len());
        let mut records = fw::RunRecords::default();
        let mut last_run = None;
        for turn in turns {
            let run_id = fw::RunId::new_v4();
            let started_ms = turn.started_at_ms.max(0) as u64;
            let finished_ms = turn.finished_at_ms.max(turn.started_at_ms).max(0) as u64;
            runs.push(fw::HistoryRun {
                id: run_id,
                session_id: session_code.to_owned(),
                parent_run_id: None,
                root_run_id: run_id,
                status: fw::HistoryStatus::Completed,
                started_at_ms: started_ms,
                finished_at_ms: Some(finished_ms),
                error: None,
            });
            if !turn.user_text.trim().is_empty() {
                records.messages.push(fw::RunMessage::in_context(
                    imported_message(run_id, fw::Role::User, &turn.user_text, started_ms),
                    fw::Message::user(&turn.user_text),
                ));
            }
            if !turn.assistant_text.trim().is_empty() {
                records.messages.push(fw::RunMessage::in_context(
                    imported_message(run_id, fw::Role::Assistant, &turn.assistant_text, finished_ms),
                    fw::Message::assistant(&turn.assistant_text),
                ));
            }
            last_run = Some(run_id);
        }
        PreparedTurns {
            runs,
            records,
            last_run,
        }
    }
}

/// Public text message of an imported turn.
fn imported_message(
    run_id: fw::RunId,
    role: fw::Role,
    text: &str,
    created_at_ms: u64,
) -> fw::HistoryMessage {
    let content = fw::Content::from(text);
    let mut message = fw::HistoryMessage::user(run_id, &content);
    message.role = role;
    message.created_at_ms = created_at_ms;
    message
}
