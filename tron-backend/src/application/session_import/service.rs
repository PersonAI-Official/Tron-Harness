use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use chrono::Utc;
use rusqlite::{OptionalExtension, params};
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use tron_i18n::t;

use crate::{
    application::{
        agent::{AgentManagementService, FrameworkHost},
        directory::DirectoryService,
        workspace::WorkspaceService,
    },
    domain::{
        auth::AuthenticatedUser,
        session_import::{
            DuplicatePolicy, ImportItemStatus, ImportJobStatus, ImportSourceKind, OnboardingAction,
            OnboardingStatus, SessionImportError, WorkspaceMappingMode,
        },
        workspace::{WorkspaceListQuery, WorkspaceStatus, WorkspaceTreeNode},
    },
    shared::{id::SnowflakeIdProvider, locale::SupportedLocale},
};

use super::{
    providers::{self, types::ImportSourceKind as ProviderSourceKind},
    writer::{ImportSessionParams, ImportWriteOutcome, SessionImportWriter, WriterTurn},
};

#[derive(Debug, Clone)]
pub struct OnboardingStatusView {
    pub should_prompt: bool,
    pub status: OnboardingStatus,
    pub detected_sources: Vec<DiscoverSourceView>,
}

#[derive(Debug, Clone)]
pub struct DiscoverSourceView {
    pub provider: ImportSourceKind,
    pub available: bool,
    pub root_path: Option<String>,
    pub workspace_count: usize,
    pub session_count: usize,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DiscoverSessionView {
    pub external_session_id: String,
    pub provider: ImportSourceKind,
    pub title: String,
    pub turn_count: usize,
    pub created_at: i64,
    pub updated_at: i64,
    pub cwd: Option<String>,
    pub already_imported: bool,
    pub existing_tron_session_code: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DiscoverWorkspaceGroupView {
    pub group_key: String,
    pub display_name: String,
    pub canonical_path: Option<String>,
    pub is_default_bucket: bool,
    pub providers: Vec<ImportSourceKind>,
    pub suggested_mode: WorkspaceMappingMode,
    pub matched_directory_code: Option<String>,
    pub can_register: bool,
    pub sessions: Vec<DiscoverSessionView>,
}

#[derive(Debug, Clone)]
pub struct DiscoverResult {
    pub workspace_code: String,
    pub sources: Vec<DiscoverSourceView>,
    pub workspace_groups: Vec<DiscoverWorkspaceGroupView>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceMappingParam {
    pub group_key: String,
    pub mode: WorkspaceMappingMode,
    pub name: Option<String>,
    pub path: Option<String>,
    pub target_directory_code: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SessionSelectionParam {
    pub provider: ImportSourceKind,
    pub external_session_id: String,
    pub group_key: String,
}

#[derive(Debug, Clone)]
pub struct StartImportJobCommand {
    pub workspace_code: String,
    pub workspace_mappings: Vec<WorkspaceMappingParam>,
    pub selections: Vec<SessionSelectionParam>,
    pub duplicate_policy: DuplicatePolicy,
}

#[derive(Debug, Clone)]
pub struct CreatedWorkspaceSummary {
    pub group_key: String,
    pub directory_code: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct ImportJobItemView {
    pub provider: ImportSourceKind,
    pub external_session_id: String,
    pub title: String,
    pub status: ImportItemStatus,
    pub tron_session_code: Option<String>,
    pub tron_workspace_code: Option<String>,
    pub bound_agent_code: Option<String>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ImportJobSnapshot {
    pub job_id: String,
    pub status: ImportJobStatus,
    pub processed: usize,
    pub total: usize,
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_title: Option<String>,
    pub reused_workspace_count: usize,
    pub created_workspaces: Vec<CreatedWorkspaceSummary>,
    pub items: Vec<ImportJobItemView>,
}

struct ImportJobState {
    user_code: String,
    snapshot: ImportJobSnapshot,
    reused_workspaces: HashSet<String>,
    cancel_token: CancellationToken,
}

#[derive(Clone)]
pub struct SessionImportService {
    framework_host: FrameworkHost,
    workspaces: WorkspaceService,
    directories: DirectoryService,
    writer: SessionImportWriter,
    jobs: Arc<RwLock<HashMap<String, ImportJobState>>>,
    id_provider: Arc<dyn SnowflakeIdProvider>,
}

impl SessionImportService {
    pub fn new(
        framework_host: FrameworkHost,
        workspaces: WorkspaceService,
        directories: DirectoryService,
        agent_management: AgentManagementService,
        id_provider: Arc<dyn SnowflakeIdProvider>,
    ) -> Self {
        let writer = SessionImportWriter::new(
            framework_host.clone(),
            directories.clone(),
            agent_management,
            id_provider.clone(),
        );
        Self {
            framework_host,
            workspaces,
            directories,
            writer,
            jobs: Arc::new(RwLock::new(HashMap::new())),
            id_provider,
        }
    }

    pub async fn onboarding_status(
        &self,
        user_code: &str,
    ) -> Result<OnboardingStatusView, SessionImportError> {
        let db = self
            .framework_host
            .shared_database()
            .await
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;

        let user_key = user_code.trim().to_owned();
        let existing_status: Option<String> = db
            .call_read(move |c| {
                c.query_row(
                    "SELECT status FROM session_import_onboarding_states WHERE user_code = ?1",
                    [&user_key],
                    |row| row.get(0),
                )
                .optional()
            })
            .await
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;

        if let Some(raw_status) = existing_status
            && let Some(status) = OnboardingStatus::from_db(&raw_status)
        {
            return Ok(OnboardingStatusView {
                should_prompt: false,
                status,
                detected_sources: Vec::new(),
            });
        }

        let (mut excluded, imported_map) = self.load_exclusion_sets().await?;
        excluded.extend(imported_map.into_keys());
        let probe_results = tokio::task::spawn_blocking(move || providers::quick_probe(&excluded))
            .await
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;

        let total_sessions: usize = probe_results.iter().map(|s| s.session_count).sum();
        let probe_failed = probe_results.iter().any(|source| source.error.is_some());
        let detected_sources = probe_results.into_iter().map(map_source_summary).collect();

        if total_sessions == 0 {
            if probe_failed {
                return Ok(OnboardingStatusView {
                    should_prompt: false,
                    status: OnboardingStatus::Pending,
                    detected_sources,
                });
            }
            self.persist_onboarding_state(user_code, OnboardingStatus::AutoSkipped)
                .await?;
            return Ok(OnboardingStatusView {
                should_prompt: false,
                status: OnboardingStatus::AutoSkipped,
                detected_sources,
            });
        }

        Ok(OnboardingStatusView {
            should_prompt: true,
            status: OnboardingStatus::Pending,
            detected_sources,
        })
    }

    pub async fn onboarding_dismiss(
        &self,
        user_code: &str,
        action: OnboardingAction,
    ) -> Result<OnboardingStatus, SessionImportError> {
        let status = match action {
            OnboardingAction::Dismiss => OnboardingStatus::Dismissed,
            OnboardingAction::Complete => OnboardingStatus::Completed,
        };
        self.persist_onboarding_state(user_code, status).await?;
        Ok(status)
    }

    pub async fn discover(
        &self,
        workspace_code: Option<&str>,
        providers_filter: Option<Vec<ImportSourceKind>>,
    ) -> Result<DiscoverResult, SessionImportError> {
        let (tron_managed, already_imported) = self.load_exclusion_sets().await?;
        let provider_list: Vec<ProviderSourceKind> = providers_filter
            .unwrap_or_else(|| ImportSourceKind::all().to_vec())
            .into_iter()
            .map(to_provider_kind)
            .collect();
        let (sources_raw, groups_raw) = tokio::task::spawn_blocking(move || {
            providers::discover_all(&provider_list, &tron_managed)
        })
        .await
        .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;

        let workspace_code = match workspace_code
            .map(str::trim)
            .filter(|code| !code.is_empty())
        {
            Some(code) => code.to_owned(),
            None => find_default_workspace_code(&self.list_active_workspaces()?)
                .ok_or(SessionImportError::SpaceNotFound)?,
        };
        self.require_active_space(&workspace_code)?;
        let active_directories = self
            .directories
            .list(&workspace_code)
            .map_err(|error| SessionImportError::StorageFailure(format!("{error:?}")))?;

        let sources = sources_raw.into_iter().map(map_source_summary).collect();
        let workspace_groups = groups_raw
            .into_iter()
            .map(|group| {
                let candidate_path = group.canonical_path.as_deref();
                let can_register = !group.is_default_bucket
                    && candidate_path.is_some_and(|path| std::path::Path::new(path).is_dir());
                let matched_directory_code = active_directories
                    .iter()
                    .find(|directory| {
                        directory.available
                            && directory.execution_host == "server"
                            && providers::normalize_path(&directory.path).as_deref()
                                == candidate_path
                    })
                    .map(|directory| directory.directory_code.clone());
                let suggested_mode = if matched_directory_code.is_some() {
                    WorkspaceMappingMode::Existing
                } else if can_register {
                    WorkspaceMappingMode::Create
                } else {
                    WorkspaceMappingMode::QuickChat
                };

                let sessions = group
                    .sessions
                    .into_iter()
                    .map(|session| {
                        let key = (session.provider, session.external_session_id.clone());
                        let existing_tron = already_imported.get(&key).cloned();
                        DiscoverSessionView {
                            external_session_id: session.external_session_id,
                            provider: from_provider_kind(session.provider),
                            title: session.title,
                            turn_count: session.turn_count,
                            created_at: session.created_at_ms,
                            updated_at: session.updated_at_ms,
                            cwd: session.cwd,
                            already_imported: existing_tron.is_some(),
                            existing_tron_session_code: existing_tron,
                        }
                    })
                    .collect();

                DiscoverWorkspaceGroupView {
                    group_key: group.group_key,
                    display_name: group.display_name,
                    canonical_path: group.canonical_path,
                    is_default_bucket: group.is_default_bucket,
                    providers: group
                        .providers
                        .into_iter()
                        .map(from_provider_kind)
                        .collect(),
                    suggested_mode,
                    matched_directory_code,
                    can_register,
                    sessions,
                }
            })
            .collect();

        Ok(DiscoverResult {
            workspace_code,
            sources,
            workspace_groups,
        })
    }

    pub async fn start_job(
        &self,
        actor: AuthenticatedUser,
        command: StartImportJobCommand,
        locale: SupportedLocale,
    ) -> Result<(String, usize), SessionImportError> {
        if command.selections.is_empty() {
            return Err(SessionImportError::EmptySelection);
        }

        self.require_active_space(&command.workspace_code)?;
        let mut mapping_map = HashMap::new();
        for mapping in &command.workspace_mappings {
            match mapping.mode {
                WorkspaceMappingMode::Create => {
                    if mapping
                        .name
                        .as_deref()
                        .map(str::trim)
                        .is_none_or(|name| name.is_empty() || name.chars().count() > 200)
                    {
                        return Err(SessionImportError::WorkspaceNameRequired);
                    }
                    if !mapping.path.as_deref().map(str::trim).is_some_and(|path| {
                        let path = std::path::Path::new(path);
                        path.is_absolute() && path.is_dir()
                    }) {
                        return Err(SessionImportError::WorkspacePathUnavailable);
                    }
                }
                WorkspaceMappingMode::Existing => {
                    let target = mapping
                        .target_directory_code
                        .as_deref()
                        .map(str::trim)
                        .filter(|code| !code.is_empty())
                        .ok_or(SessionImportError::WorkspaceNotFound)?;
                    let directory = self
                        .directories
                        .resolve(&command.workspace_code, target)
                        .map_err(|_| SessionImportError::WorkspaceNotFound)?;
                    if directory.execution_host != "server"
                        || !std::path::Path::new(&directory.canonical_path).is_dir()
                    {
                        return Err(SessionImportError::WorkspacePathUnavailable);
                    }
                }
                WorkspaceMappingMode::QuickChat => {}
            }
            if mapping_map
                .insert(mapping.group_key.clone(), mapping.clone())
                .is_some()
            {
                return Err(SessionImportError::InvalidRequest);
            }
        }

        for selection in &command.selections {
            if !mapping_map.contains_key(&selection.group_key) {
                return Err(SessionImportError::MappingMissing);
            }
        }

        let id = self
            .id_provider
            .next_id()
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?
            .value();
        let job_id = format!("IMP-{id}");
        let total = command.selections.len();
        let cancel_token = CancellationToken::new();

        let initial_snapshot = ImportJobSnapshot {
            job_id: job_id.clone(),
            status: ImportJobStatus::Running,
            processed: 0,
            total,
            succeeded: 0,
            skipped: 0,
            failed: 0,
            current_title: None,
            reused_workspace_count: 0,
            created_workspaces: Vec::new(),
            items: Vec::with_capacity(total),
        };

        {
            let mut jobs = self.jobs.write().await;
            jobs.insert(
                job_id.clone(),
                ImportJobState {
                    user_code: actor.user_code.clone(),
                    snapshot: initial_snapshot,
                    reused_workspaces: HashSet::new(),
                    cancel_token: cancel_token.clone(),
                },
            );
        }

        let service = self.clone();
        let job_id_bg = job_id.clone();
        tokio::spawn(async move {
            service
                .run_import_job(job_id_bg, actor, command, mapping_map, cancel_token, locale)
                .await;
        });

        Ok((job_id, total))
    }

    pub async fn get_job(
        &self,
        user_code: &str,
        job_id: &str,
    ) -> Result<ImportJobSnapshot, SessionImportError> {
        let jobs = self.jobs.read().await;
        jobs.get(job_id)
            .filter(|state| state.user_code == user_code)
            .map(|state| state.snapshot.clone())
            .ok_or(SessionImportError::JobNotFound)
    }

    pub async fn cancel_job(
        &self,
        user_code: &str,
        job_id: &str,
    ) -> Result<bool, SessionImportError> {
        let jobs = self.jobs.read().await;
        let state = jobs
            .get(job_id)
            .filter(|state| state.user_code == user_code)
            .ok_or(SessionImportError::JobNotFound)?;
        if state.snapshot.status != ImportJobStatus::Running {
            return Ok(false);
        }
        state.cancel_token.cancel();
        Ok(true)
    }

    async fn run_import_job(
        &self,
        job_id: String,
        actor: AuthenticatedUser,
        command: StartImportJobCommand,
        mapping_map: HashMap<String, WorkspaceMappingParam>,
        cancel_token: CancellationToken,
        locale: SupportedLocale,
    ) {
        let tron_managed = match self.load_exclusion_sets().await {
            Ok((managed, _)) => managed,
            Err(error) => {
                let mut jobs = self.jobs.write().await;
                if let Some(state) = jobs.get_mut(&job_id) {
                    state.snapshot.status = ImportJobStatus::Failed;
                    tracing::error!(job_id = %job_id, error = %error, "failed to load exclusion sets for import job");
                }
                return;
            }
        };

        let workspace_code = command.workspace_code.clone();

        for selection in command.selections {
            if cancel_token.is_cancelled() {
                let mut jobs = self.jobs.write().await;
                if let Some(state) = jobs.get_mut(&job_id) {
                    state.snapshot.status = ImportJobStatus::Cancelled;
                }
                return;
            }

            let p_kind = to_provider_kind(selection.provider);
            let ext_id = selection.external_session_id.clone();
            let managed_clone = tron_managed.clone();

            let transcript_res = tokio::task::spawn_blocking(move || {
                providers::load_transcript(p_kind, &ext_id, &managed_clone)
            })
            .await;

            let transcript = match transcript_res {
                Ok(Ok(transcript)) => transcript,
                Ok(Err(msg)) => {
                    let err = SessionImportError::SessionNotFound(msg);
                    let (code, message) = error_code_and_message(&err, locale);
                    self.record_item_result(
                        &job_id,
                        ImportJobItemView {
                            provider: selection.provider,
                            external_session_id: selection.external_session_id,
                            title: String::new(),
                            status: ImportItemStatus::Failed,
                            tron_session_code: None,
                            tron_workspace_code: None,
                            bound_agent_code: None,
                            error_code: Some(code.to_owned()),
                            error_message: Some(message),
                        },
                    )
                    .await;
                    continue;
                }
                Err(join_err) => {
                    let err = SessionImportError::StorageFailure(join_err.to_string());
                    let (code, message) = error_code_and_message(&err, locale);
                    self.record_item_result(
                        &job_id,
                        ImportJobItemView {
                            provider: selection.provider,
                            external_session_id: selection.external_session_id,
                            title: String::new(),
                            status: ImportItemStatus::Failed,
                            tron_session_code: None,
                            tron_workspace_code: None,
                            bound_agent_code: None,
                            error_code: Some(code.to_owned()),
                            error_message: Some(message),
                        },
                    )
                    .await;
                    continue;
                }
            };

            if cancel_token.is_cancelled() {
                break;
            }

            let title = transcript.title.clone();
            if let Some(state) = self.jobs.write().await.get_mut(&job_id) {
                state.snapshot.current_title = Some(title.clone());
            }
            let params = ImportSessionParams {
                provider: selection.provider,
                external_session_id: transcript.external_session_id,
                external_workspace_key: transcript.external_workspace_id,
                workspace_code: workspace_code.clone(),
                mapping: mapping_map[&selection.group_key].clone(),
                user_code: Some(actor.user_code.clone()),
                title: title.clone(),
                original_cwd: transcript.original_cwd,
                created_at_ms: transcript.created_at_ms,
                updated_at_ms: transcript.updated_at_ms,
                turns: transcript
                    .turns
                    .into_iter()
                    .map(|turn| WriterTurn {
                        started_at_ms: turn.started_at_ms,
                        finished_at_ms: turn.finished_at_ms,
                        user_text: turn.user_text,
                        assistant_text: turn.assistant_text,
                    })
                    .collect(),
                supports_external_binding: transcript.supports_external_binding,
                duplicate_policy: command.duplicate_policy,
            };

            match self.writer.import_session(params).await {
                Ok(ImportWriteOutcome::Succeeded {
                    tron_session_code,
                    tron_workspace_code,
                    bound_agent_code,
                    directory,
                }) => {
                    if let Some(directory) = directory
                        && let Some(state) = self.jobs.write().await.get_mut(&job_id)
                    {
                        if directory.created {
                            state
                                .snapshot
                                .created_workspaces
                                .push(CreatedWorkspaceSummary {
                                    group_key: selection.group_key.clone(),
                                    directory_code: directory.code,
                                    name: directory.name,
                                });
                        } else if !state
                            .snapshot
                            .created_workspaces
                            .iter()
                            .any(|created| created.directory_code == directory.code)
                        {
                            state.reused_workspaces.insert(directory.code);
                            state.snapshot.reused_workspace_count = state.reused_workspaces.len();
                        }
                    }
                    if let Err(error) = self
                        .persist_onboarding_state(&actor.user_code, OnboardingStatus::Completed)
                        .await
                    {
                        tracing::warn!(%job_id, %error, "failed to update session import onboarding state");
                    }
                    self.record_item_result(
                        &job_id,
                        ImportJobItemView {
                            provider: selection.provider,
                            external_session_id: selection.external_session_id,
                            title,
                            status: ImportItemStatus::Succeeded,
                            tron_session_code: Some(tron_session_code),
                            tron_workspace_code: Some(tron_workspace_code),
                            bound_agent_code: Some(bound_agent_code),
                            error_code: None,
                            error_message: None,
                        },
                    )
                    .await;
                }
                Ok(ImportWriteOutcome::Skipped {
                    existing_tron_session_code,
                    tron_workspace_code,
                }) => {
                    self.record_item_result(
                        &job_id,
                        ImportJobItemView {
                            provider: selection.provider,
                            external_session_id: selection.external_session_id,
                            title,
                            status: ImportItemStatus::Skipped,
                            tron_session_code: Some(existing_tron_session_code),
                            tron_workspace_code: Some(tron_workspace_code),
                            bound_agent_code: None,
                            error_code: None,
                            error_message: None,
                        },
                    )
                    .await;
                }
                Err(error) => {
                    let (code, message) = error_code_and_message(&error, locale);
                    self.record_item_result(
                        &job_id,
                        ImportJobItemView {
                            provider: selection.provider,
                            external_session_id: selection.external_session_id,
                            title,
                            status: ImportItemStatus::Failed,
                            tron_session_code: None,
                            tron_workspace_code: Some(workspace_code.clone()),
                            bound_agent_code: None,
                            error_code: Some(code.to_owned()),
                            error_message: Some(message),
                        },
                    )
                    .await;
                }
            }
        }

        let mut jobs = self.jobs.write().await;
        if let Some(state) = jobs.get_mut(&job_id)
            && state.snapshot.status == ImportJobStatus::Running
        {
            state.snapshot.status = if cancel_token.is_cancelled() {
                ImportJobStatus::Cancelled
            } else {
                ImportJobStatus::Completed
            };
        }
    }

    fn require_active_space(&self, code: &str) -> Result<(), SessionImportError> {
        if !self.workspaces.workspace_is_active(code).unwrap_or(false) {
            return Err(SessionImportError::SpaceNotFound);
        }
        Ok(())
    }

    async fn record_item_result(&self, job_id: &str, item: ImportJobItemView) {
        let mut jobs = self.jobs.write().await;
        if let Some(state) = jobs.get_mut(job_id) {
            state.snapshot.current_title = None;
            state.snapshot.processed += 1;
            match item.status {
                ImportItemStatus::Succeeded => state.snapshot.succeeded += 1,
                ImportItemStatus::Skipped => state.snapshot.skipped += 1,
                ImportItemStatus::Failed => state.snapshot.failed += 1,
            }
            state.snapshot.items.push(item);
        }
    }

    async fn persist_onboarding_state(
        &self,
        user_code: &str,
        status: OnboardingStatus,
    ) -> Result<(), SessionImportError> {
        let db = self
            .framework_host
            .shared_database()
            .await
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;
        let user_key = user_code.trim().to_owned();
        let status_str = status.as_str().to_owned();
        let now_ms = Utc::now().timestamp_millis();
        db.call(move |c| {
            c.execute(
                "INSERT INTO session_import_onboarding_states(user_code, status, updated_at_ms)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(user_code) DO UPDATE SET
                    status = excluded.status,
                    updated_at_ms = excluded.updated_at_ms",
                params![user_key, status_str, now_ms],
            )?;
            Ok::<_, rusqlite::Error>(())
        })
        .await
        .map_err(|e| SessionImportError::StorageFailure(e.to_string()))
    }

    /// External sessions Tron already manages (live bindings, excluding ones
    /// that originated from an import) and the imports recorded so far. Bindings
    /// live in session context keys, enumerated per known adapter and agent
    /// code through the batched context read; the imports are a business table.
    async fn load_exclusion_sets(
        &self,
    ) -> Result<
        (
            HashSet<(ProviderSourceKind, String)>,
            HashMap<(ProviderSourceKind, String), String>,
        ),
        SessionImportError,
    > {
        let storage = |error: String| SessionImportError::StorageFailure(error);
        let db = self
            .framework_host
            .shared_database()
            .await
            .map_err(|e| storage(e.to_string()))?;
        let already_imported: HashMap<(ProviderSourceKind, String), String> = db
            .call_read(|c| {
                let mut already_imported = HashMap::new();
                let mut stmt_imp = c.prepare(
                    "SELECT i.provider, i.external_session_id, i.tron_session_code
                     FROM external_session_imports i
                     JOIN workspace_session_links l ON l.session_id = i.tron_session_code",
                )?;
                let mut rows_imp = stmt_imp.query([])?;
                while let Some(row) = rows_imp.next()? {
                    let provider_raw: String = row.get(0)?;
                    let ext_id: String = row.get(1)?;
                    let tron_code: String = row.get(2)?;
                    if let Ok(kind) = provider_raw.parse::<ProviderSourceKind>() {
                        already_imported.insert((kind, ext_id), tron_code);
                    }
                }
                Ok::<_, rusqlite::Error>(already_imported)
            })
            .await
            .map_err(|e| storage(e.to_string()))?;
        let framework = self
            .framework_host
            .storage_framework()
            .await
            .map_err(|e| storage(e.to_string()))?;
        let sessions = framework
            .sessions()
            .map_err(|e| storage(e.to_string()))?;
        let mut session_ids: Vec<String> = Vec::new();
        let mut after: Option<String> = None;
        loop {
            const PAGE: usize = 500;
            let page = sessions
                .store
                .list_sessions(after.as_deref(), PAGE)
                .await
                .map_err(|e| storage(e.to_string()))?;
            after = page.last().map(|record| record.id.clone());
            let full = page.len() == PAGE;
            session_ids.extend(page.into_iter().map(|record| record.id));
            if after.is_none() || !full {
                break;
            }
        }
        if session_ids.is_empty() {
            return Ok((HashSet::new(), already_imported));
        }
        let mut agent_codes: std::collections::BTreeSet<String> = db
            .call_read(|c| {
                let mut query = c.prepare(
                    "SELECT DISTINCT agent_code FROM workspace_session_links WHERE agent_code IS NOT NULL",
                )?;
                let codes = query
                    .query_map([], |row| row.get::<_, String>(0))?
                    .collect::<Result<std::collections::BTreeSet<String>, _>>()?;
                Ok::<_, rusqlite::Error>(codes)
            })
            .await
            .map_err(|e| storage(e.to_string()))?;
        agent_codes.insert("main-agent".into());
        let origins = sessions
            .read_contexts(&session_ids, "tron.import-origin")
            .await
            .map_err(|e| storage(e.to_string()))?;
        let mut tron_managed = HashSet::new();
        for provider in ImportSourceKind::all() {
            agent_codes.insert(provider.system_agent_code().to_owned());
            for agent in &agent_codes {
                let key = format!("tron.external/{}/{}", provider.runtime_adapter_code(), agent);
                let bindings = sessions
                    .read_contexts(&session_ids, &key)
                    .await
                    .map_err(|e| storage(e.to_string()))?;
                for (binding, origin) in bindings.into_iter().zip(origins.iter()) {
                    let Some((_, serde_json::Value::String(ext_id))) = binding else {
                        continue;
                    };
                    let trimmed = ext_id.trim();
                    let is_import_origin = origin
                        .as_ref()
                        .map(|(_, value)| value)
                        .is_some_and(|origin| {
                            origin["provider"].as_str() == Some(provider.as_str())
                                && origin["externalSessionId"].as_str() == Some(trimmed)
                        });
                    if !trimmed.is_empty() && !is_import_origin {
                        tron_managed.insert((to_provider_kind(provider), trimmed.to_owned()));
                    }
                }
            }
        }
        Ok((tron_managed, already_imported))
    }

    fn list_active_workspaces(&self) -> Result<Vec<(String, String)>, SessionImportError> {
        let tree = self
            .workspaces
            .list_workspaces(WorkspaceListQuery {
                include_archived: Some(false),
                search: None,
                status: Some(WorkspaceStatus::Active),
                root_only: None,
            })
            .map_err(|e| SessionImportError::StorageFailure(e.to_string()))?;
        let mut out = Vec::new();
        flatten_workspace_nodes(&tree, &mut out);
        Ok(out)
    }
}

pub fn error_code_and_message(
    error: &SessionImportError,
    locale: SupportedLocale,
) -> (&'static str, String) {
    match error {
        SessionImportError::InvalidRequest => (
            "SESSION_IMPORT_INVALID_REQUEST",
            t!("error.session_import.invalid_request", locale = locale).to_string(),
        ),
        SessionImportError::EmptySelection => (
            "SESSION_IMPORT_EMPTY_SELECTION",
            t!("error.session_import.empty_selection", locale = locale).to_string(),
        ),
        SessionImportError::JobNotFound => (
            "SESSION_IMPORT_JOB_NOT_FOUND",
            t!("error.session_import.job_not_found", locale = locale).to_string(),
        ),
        SessionImportError::SpaceNotFound => (
            "SESSION_IMPORT_SPACE_NOT_FOUND",
            t!("error.session_import.space_not_found", locale = locale).to_string(),
        ),
        SessionImportError::WorkspacePathUnavailable => (
            "SESSION_IMPORT_WORKSPACE_PATH_UNAVAILABLE",
            t!(
                "error.session_import.workspace_path_unavailable",
                locale = locale
            )
            .to_string(),
        ),
        SessionImportError::WorkspaceNotFound => (
            "SESSION_IMPORT_WORKSPACE_NOT_FOUND",
            t!("error.session_import.workspace_not_found", locale = locale).to_string(),
        ),
        SessionImportError::WorkspaceNameRequired => (
            "SESSION_IMPORT_WORKSPACE_NAME_REQUIRED",
            t!(
                "error.session_import.workspace_name_required",
                locale = locale
            )
            .to_string(),
        ),
        SessionImportError::MappingMissing => (
            "SESSION_IMPORT_MAPPING_MISSING",
            t!("error.session_import.mapping_missing", locale = locale).to_string(),
        ),
        SessionImportError::SourceUnavailable(_) => (
            "SESSION_IMPORT_SOURCE_UNAVAILABLE",
            t!("error.session_import.source_unavailable", locale = locale).to_string(),
        ),
        SessionImportError::SessionNotFound(_) => (
            "SESSION_IMPORT_SESSION_NOT_FOUND",
            t!("error.session_import.session_not_found", locale = locale).to_string(),
        ),
        SessionImportError::AlreadyImported => (
            "SESSION_IMPORT_ALREADY_IMPORTED",
            t!("error.session_import.already_imported", locale = locale).to_string(),
        ),
        SessionImportError::Cancelled => (
            "SESSION_IMPORT_CANCELLED",
            t!("error.session_import.cancelled", locale = locale).to_string(),
        ),
        SessionImportError::StorageFailure(_) => (
            "SESSION_IMPORT_STORAGE_FAILURE",
            t!("error.session_import.storage_failure", locale = locale).to_string(),
        ),
    }
}

fn to_provider_kind(kind: ImportSourceKind) -> ProviderSourceKind {
    match kind {
        ImportSourceKind::OpenCode => ProviderSourceKind::OpenCode,
        ImportSourceKind::Codex => ProviderSourceKind::Codex,
        ImportSourceKind::Dsh => ProviderSourceKind::Dsh,
    }
}

fn from_provider_kind(kind: ProviderSourceKind) -> ImportSourceKind {
    match kind {
        ProviderSourceKind::OpenCode => ImportSourceKind::OpenCode,
        ProviderSourceKind::Codex => ImportSourceKind::Codex,
        ProviderSourceKind::Dsh => ImportSourceKind::Dsh,
    }
}

fn map_source_summary(summary: providers::SourceProbeSummary) -> DiscoverSourceView {
    DiscoverSourceView {
        provider: from_provider_kind(summary.provider),
        available: summary.available,
        root_path: summary.root_path.map(|p| p.to_string_lossy().into_owned()),
        workspace_count: summary.workspace_count,
        session_count: summary.session_count,
        error: summary.error,
    }
}

fn flatten_workspace_nodes(nodes: &[WorkspaceTreeNode], out: &mut Vec<(String, String)>) {
    for node in nodes {
        out.push((node.workspace_code.clone(), node.name.clone()));
        flatten_workspace_nodes(&node.children, out);
    }
}

fn find_default_workspace_code(workspaces: &[(String, String)]) -> Option<String> {
    workspaces
        .iter()
        .find(|(_, name)| name.eq_ignore_ascii_case("Defaults"))
        .or_else(|| workspaces.first())
        .map(|(code, _)| code.clone())
}
