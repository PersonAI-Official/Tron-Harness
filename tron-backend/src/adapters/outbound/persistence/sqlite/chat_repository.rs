//! Tron owns only workspace/business links. Session lifecycle and presentation
//! history are stored through Framework services on the injected connection.
use super::framework_storage::{blocking, business_transaction, chat_error};
use super::in_lists::InList;
use crate::{
    application::{
        agent::FrameworkHost,
        chat::{
            ChatContainer, ChatContainerSnapshot, ChatRepository, ContainerMutation,
            CreateSessionFuture, PendingInteractionCounts,
        },
    },
    domain::{agent::ToolExecutionMode, chat::*},
    shared::time::{timestamp_from_millis, timestamp_to_millis},
};
use eliteforge_agent_core as fw;
use eliteforge_agent_official_plugin_goal::GoalFrameworkExt;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

mod container;

/// Chat sessions of the Tron product: business links in the Tron database plus
/// Framework session and history stores on the same connection.
pub struct SqliteChatRepository {
    host: FrameworkHost,
}

/// Scalar columns of `workspace_session_links` in binding order; `session_id`
/// and `sort_order` are selected next to them. The session record they project
/// lives in the Framework session store, never in this table.
const LINK_COLUMNS: &str = "link_id, workspace_code, project_code, directory_code, working_directory_code, user_code, task_code, source_type, source_code, agent_code, execution_mode, plan_mode";
/// Session context key of the external runtime reference: `{"sessionId": …}`.
pub(crate) const EXTERNAL_REFERENCE_KEY: &str = "tron.external-reference";
/// Session context key holding private delivery records as a JSON list.
const ARTIFACTS_KEY: &str = "tron.artifacts";
/// Compare-and-set attempts of a context list before reporting a conflict.
const CONTEXT_RETRY_LIMIT: usize = 8;
/// Framework pages read at once when projecting a whole session.
const HISTORY_PAGE: usize = 100;

/// Business projection of one workspace conversation.
#[derive(Clone, Debug, PartialEq)]
struct Link {
    session_id: String,
    link_id: i64,
    workspace_code: String,
    project_code: Option<String>,
    directory_code: Option<String>,
    working_directory_code: Option<String>,
    user_code: Option<String>,
    task_code: Option<String>,
    source_type: ChatSessionSourceType,
    source_code: Option<String>,
    agent_code: Option<String>,
    execution_mode: ToolExecutionMode,
    plan_mode: bool,
    sort_order: Option<i64>,
}

fn decode_code<T: serde::de::DeserializeOwned>(value: String) -> rusqlite::Result<T> {
    serde_json::from_value(Value::String(value))
        .map_err(|_| rusqlite::Error::InvalidColumnType(0, "code".into(), rusqlite::types::Type::Text))
}

fn encode_code<T: Serialize>(value: T) -> rusqlite::types::Value {
    rusqlite::types::Value::Text(
        serde_json::to_value(value)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_default(),
    )
}

/// `session_id, {LINK_COLUMNS}, sort_order` row, as selected by [`link_query`].
fn link_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Link> {
    Ok(Link {
        session_id: row.get(0)?,
        link_id: row.get(1)?,
        workspace_code: row.get(2)?,
        project_code: row.get(3)?,
        directory_code: row.get(4)?,
        working_directory_code: row.get(5)?,
        user_code: row.get(6)?,
        task_code: row.get(7)?,
        source_type: decode_code(row.get(8)?)?,
        source_code: row.get(9)?,
        agent_code: row.get(10)?,
        execution_mode: decode_code(row.get(11)?)?,
        plan_mode: row.get::<_, i64>(12)? != 0,
        sort_order: row.get(13)?,
    })
}
fn link_query(clause: &str) -> String {
    format!("SELECT session_id, {LINK_COLUMNS}, sort_order FROM workspace_session_links {clause}")
}
fn text(value: Option<String>) -> rusqlite::types::Value {
    value.map(rusqlite::types::Value::Text).unwrap_or(rusqlite::types::Value::Null)
}
fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
fn millis(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Scalar columns of `chat_session_plans` in binding order.
const PLAN_COLUMNS: &str = "session_id, plan_id, title, summary, status, revision, relative_path, content_sha256, byte_size, last_run_code, approved_revision, approved_at, created_at, updated_at";

fn session_plan_status(value: &str) -> rusqlite::Result<SessionPlanStatus> {
    match value {
        "DRAFT" => Ok(SessionPlanStatus::Draft),
        "APPROVED" => Ok(SessionPlanStatus::Approved),
        "SUPERSEDED" => Ok(SessionPlanStatus::Superseded),
        _ => Err(rusqlite::Error::InvalidColumnType(
            4,
            "status".into(),
            rusqlite::types::Type::Text,
        )),
    }
}

fn session_plan_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionPlanMetadata> {
    Ok(SessionPlanMetadata {
        plan_id: row.get(1)?,
        session_code: row.get(0)?,
        title: row.get(2)?,
        summary: row.get(3)?,
        status: session_plan_status(&row.get::<_, String>(4)?)?,
        revision: row.get(5)?,
        relative_path: row.get(6)?,
        content_sha256: row.get(7)?,
        byte_size: row.get::<_, i64>(8)?.max(0) as u64,
        last_run_code: row.get(9)?,
        approved_revision: row.get(10)?,
        approved_at: row.get::<_, Option<i64>>(11)?.map(timestamp_from_millis),
        created_at: timestamp_from_millis(row.get(12)?),
        updated_at: timestamp_from_millis(row.get(13)?),
    })
}

fn load_session_plan_row(
    connection: &rusqlite::Connection,
    session_code: &str,
) -> rusqlite::Result<Option<SessionPlanMetadata>> {
    connection
        .query_row(
            &format!("SELECT {PLAN_COLUMNS} FROM chat_session_plans WHERE session_id=?1"),
            [session_code],
            session_plan_row,
        )
        .optional()
}

fn upsert_session_plan_row(
    connection: &rusqlite::Connection,
    metadata: &SessionPlanMetadata,
) -> rusqlite::Result<SessionPlanMetadata> {
    let status = match metadata.status {
        SessionPlanStatus::Draft => "DRAFT",
        SessionPlanStatus::Approved => "APPROVED",
        SessionPlanStatus::Superseded => "SUPERSEDED",
    };
    let created_at = timestamp_to_millis(&metadata.created_at);
    let updated_at = timestamp_to_millis(&metadata.updated_at);
    connection.execute(
        "INSERT INTO chat_session_plans(
            session_id, plan_id, title, summary, status, revision, relative_path,
            content_sha256, byte_size, last_run_code, approved_revision, approved_at,
            created_at, updated_at
         ) VALUES (?1,?2,?3,?4,?5,1,?6,?7,?8,?9,?10,?11,?12,?13)
         ON CONFLICT(session_id) DO UPDATE SET
            title=excluded.title,
            summary=excluded.summary,
            status='DRAFT',
            revision=chat_session_plans.revision + 1,
            relative_path=excluded.relative_path,
            content_sha256=excluded.content_sha256,
            byte_size=excluded.byte_size,
            last_run_code=excluded.last_run_code,
            updated_at=excluded.updated_at",
        params![
            metadata.session_code,
            metadata.plan_id,
            metadata.title,
            metadata.summary,
            status,
            metadata.relative_path,
            metadata.content_sha256,
            millis(metadata.byte_size),
            metadata.last_run_code,
            metadata.approved_revision,
            metadata.approved_at.as_deref().map(timestamp_to_millis),
            created_at,
            updated_at,
        ],
    )?;
    load_session_plan_row(connection, &metadata.session_code)?
        .ok_or_else(|| rusqlite::Error::QueryReturnedNoRows)
}

/// Insert every scalar column; `sort_order` is written only when `order` is set.
fn insert_link(connection: &rusqlite::Connection, link: &Link, order: Option<i64>) -> rusqlite::Result<()> {
    let timestamp = now_ms();
    connection.execute(
        "INSERT INTO workspace_session_links(session_id,link_id,workspace_code,project_code,directory_code,working_directory_code,user_code,task_code,source_type,source_code,agent_code,execution_mode,plan_mode,sort_order,created_at,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
        params![
            link.session_id,
            link.link_id,
            link.workspace_code,
            link.project_code,
            link.directory_code,
            link.working_directory_code,
            link.user_code,
            link.task_code,
            encode_code(link.source_type),
            link.source_code,
            link.agent_code,
            encode_code(link.execution_mode),
            i64::from(link.plan_mode),
            order,
            timestamp,
            timestamp,
        ],
    )?;
    Ok(())
}

/// Rewrite every scalar column of one link row.
fn update_link(connection: &rusqlite::Connection, link: &Link) -> rusqlite::Result<usize> {
    connection.execute(
        "UPDATE workspace_session_links SET link_id=?2, workspace_code=?3, project_code=?4, directory_code=?5, working_directory_code=?6, user_code=?7, task_code=?8, source_type=?9, source_code=?10, agent_code=?11, execution_mode=?12, plan_mode=?13, sort_order=?14, updated_at=?15 WHERE session_id=?1",
        params![
            link.session_id,
            link.link_id,
            link.workspace_code,
            link.project_code,
            link.directory_code,
            link.working_directory_code,
            link.user_code,
            link.task_code,
            encode_code(link.source_type),
            link.source_code,
            link.agent_code,
            encode_code(link.execution_mode),
            i64::from(link.plan_mode),
            link.sort_order,
            now_ms(),
        ],
    )
}

/// First `sort_order` slot of a workspace: before the current minimum, or the
/// default starting position for an empty workspace.
fn first_sort_order(connection: &rusqlite::Connection, workspace_code: &str) -> rusqlite::Result<i64> {
    connection.query_row(
        "SELECT COALESCE(MIN(sort_order), 65536) - 65536 FROM workspace_session_links WHERE workspace_code=?1 AND sort_order IS NOT NULL",
        [workspace_code],
        |row| row.get(0),
    )
}

fn run_status_code(status: fw::HistoryStatus) -> &'static str {
    match status {
        fw::HistoryStatus::Completed => "COMPLETED",
        fw::HistoryStatus::Waiting => "AWAITING_USER_INPUT",
        fw::HistoryStatus::Running => "RUNNING",
        fw::HistoryStatus::Interrupted => "STOPPED",
        fw::HistoryStatus::Failed
        | fw::HistoryStatus::Unknown
        | fw::HistoryStatus::Planned
        | fw::HistoryStatus::Approved => "FAILED",
    }
}

/// Sidebar ordering: explicit position first, then most recently updated.
fn compare_session_order(a: &ChatSession, b: &ChatSession) -> std::cmp::Ordering {
    match (a.sort_order, b.sort_order) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
    .then_with(|| b.updated_at.cmp(&a.updated_at))
    .then_with(|| b.session_code.cmp(&a.session_code))
}

fn hidden_source(source_code: Option<&str>) -> bool {
    source_code.is_some_and(|code| code.starts_with("__assistant:") || code.starts_with("__knowledge:"))
}

impl Link {
    fn from_session(s: &ChatSession) -> Self {
        Self {
            session_id: s.session_code.clone(),
            link_id: s.id,
            workspace_code: s.workspace_code.clone(),
            project_code: s.project_code.clone(),
            directory_code: s.directory_code.clone(),
            working_directory_code: s.working_directory_code.clone(),
            user_code: s.user_code.clone(),
            task_code: s.task_code.clone(),
            source_type: s.source_type,
            source_code: s.source_code.clone(),
            agent_code: s.agent_code.clone(),
            execution_mode: s.execution_mode,
            plan_mode: s.plan_mode,
            sort_order: s.sort_order,
        }
    }
    /// A chat the user can reorder: a visible manual or capability-page conversation.
    fn movable(&self) -> bool {
        matches!(
            self.source_type,
            ChatSessionSourceType::Manual | ChatSessionSourceType::PackPage
        ) && !hidden_source(self.source_code.as_deref())
    }
}

fn chat_session(link: Link, record: fw::SessionRecord, last_run: Option<fw::HistoryRun>, runtime: Option<String>) -> ChatSession {
    let status = match record.status {
        fw::SessionStatus::Active => ChatSessionStatus::Active,
        fw::SessionStatus::Archived => ChatSessionStatus::Archived,
    };
    let (execution_mode, plan_mode) = link.execution_mode.split_plan(link.plan_mode);
    ChatSession {
        execution_mode,
        plan_mode,
        id: link.link_id,
        session_code: record.id.clone(),
        workspace_code: link.workspace_code,
        project_code: link.project_code,
        directory_code: link.directory_code,
        working_directory_code: link.working_directory_code,
        user_code: link.user_code,
        task_code: link.task_code,
        source_type: link.source_type,
        source_code: link.source_code,
        agent_code: link.agent_code,
        system_agent_session_id: runtime,
        title: record.title,
        status,
        sort_order: link.sort_order,
        last_run_code: last_run.as_ref().map(|run| run.id.to_string()),
        last_run_status: last_run
            .as_ref()
            .map(|run| run_status_code(run.status).to_owned()),
        created_at: crate::shared::time::timestamp_from_millis(millis(record.created_at_ms)),
        updated_at: crate::shared::time::timestamp_from_millis(millis(record.updated_at_ms)),
    }
}

fn runtime_session_id(reference: Option<(u64, Value)>) -> Option<String> {
    reference.and_then(|(_, value)| value["sessionId"].as_str().map(str::to_owned))
}

fn is_ask_user(presentation: &Option<Value>) -> bool {
    presentation.as_ref().and_then(|value| value["kind"].as_str()) == Some("ask_user")
}

/// One question card from its interaction presentation.
fn user_input_request(interaction: &fw::HistoryInteraction) -> Result<ChatUserInputRequest, ChatError> {
    let raw = interaction
        .presentation
        .as_ref()
        .ok_or(ChatError::StorageFailure)?;
    let questions = raw["questions"]
        .as_array()
        .ok_or(ChatError::StorageFailure)?
        .iter()
        .map(|question| {
            Ok(ChatUserInputQuestion {
                question_code: question["id"].as_str().unwrap_or_default().to_owned(),
                question: question["question"].as_str().unwrap_or_default().to_owned(),
                options: question["options"]
                    .as_array()
                    .map(|options| {
                        options
                            .iter()
                            .map(|option| ChatUserInputOption {
                                option_code: option["id"].as_str().unwrap_or_default().to_owned(),
                                label: option["label"].as_str().unwrap_or_default().to_owned(),
                                description: option["description"].as_str().map(str::to_owned),
                            })
                            .collect()
                    })
                    .unwrap_or_default(),
            })
        })
        .collect::<Result<Vec<_>, ChatError>>()?;
    Ok(ChatUserInputRequest {
        request_code: interaction.id.to_string(),
        session_code: String::new(),
        run_code: interaction.run_id.to_string(),
        assistant_message_code: None,
        intro: raw["intro"].as_str().unwrap_or_default().to_owned(),
        questions,
        answers: None,
        model_code: None,
        reasoning_effort: None,
        status: ChatUserInputRequestStatus::Pending,
        requested_at: String::new(),
        answered_at: None,
    })
}

fn user_input_answers(response: &Option<fw::InteractionResponse>) -> Option<Vec<ChatUserInputAnswer>> {
    let answers = response
        .as_ref()
        .and_then(|response| response.value.get("answers").and_then(Value::as_object).cloned())?;
    Some(
        answers
            .into_iter()
            .map(|(question_code, value)| ChatUserInputAnswer {
                question_code,
                answer_kind: if value.get("option_id").is_some() {
                    ChatUserInputAnswerKind::Option
                } else if value.get("text").is_some() {
                    ChatUserInputAnswerKind::Other
                } else {
                    ChatUserInputAnswerKind::Skipped
                },
                option_code: value["option_id"].as_str().map(str::to_owned),
                other_text: value["text"].as_str().map(str::to_owned),
            })
            .collect(),
    )
}

fn chat_message_from_history(message: fw::HistoryMessage, channel: ChatMessageChannel, actor_fallback: &str) -> Option<ChatMessage> {
    let role = match message.role {
        fw::Role::User => ChatMessageRole::User,
        fw::Role::Assistant => ChatMessageRole::Assistant,
        fw::Role::System | fw::Role::Tool => return None,
    };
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
    Some(ChatMessage {
        annotations: message.annotations,
        id: 0,
        message_code: message.id,
        session_code: String::new(),
        run_code: Some(message.run_id.to_string()),
        role,
        channel,
        actor,
        content: message
            .content
            .iter()
            .filter_map(|block| match block {
                fw::HistoryContentBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        attachments: Vec::new(),
        input_tokens: None,
        output_tokens: None,
        total_tokens: None,
        created_at: crate::shared::time::timestamp_from_millis(millis(message.created_at_ms)),
        requested_skills: message.requested_skills,
        artifacts: None,
    })
}

/// Target placement of one link, validated against the business tables. Owned,
/// so it can cross the database worker boundary.
enum Placement {
    /// Same workspace; a changed project or directory moves the link to the front.
    Within {
        project: Option<String>,
        directory: Option<String>,
        working: Option<String>,
    },
    /// Another workspace: the project may move, the directory placement resets.
    Across {
        workspace: String,
        project: Option<String>,
        working: Option<String>,
    },
}

/// Validate the placement and rewrite the link row in one business transaction.
fn relocate_link(connection: &rusqlite::Connection, mut link: Link, placement: Placement) -> Result<(), ChatError> {
    
    (|| -> Result<(), ChatError> {
        let tx = business_transaction(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(|_| ChatError::StorageFailure)?;
        let mut moved_to_front = false;
        let (project, directory, working) = match placement {
            Placement::Within { project, directory, working } => (project, directory, working),
            Placement::Across { workspace, project, working } => {
                let workspace_active: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM workspaces WHERE workspace_code=?1 AND status='active')",
                        [&workspace], |row| row.get(0),
                    )
                    .map_err(|_| ChatError::StorageFailure)?;
                if !workspace_active {
                    return Err(ChatError::WorkspaceForbidden);
                }
                moved_to_front = true;
                link.workspace_code = workspace;
                (project, None, working)
            }
        };
        if let Some(code) = project.as_deref() {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM projects WHERE project_code=?1 AND workspace_code=?2 AND status='ACTIVE')",
                    params![code, link.workspace_code], |row| row.get(0),
                )
                .map_err(|_| ChatError::StorageFailure)?;
            if !exists {
                return Err(ChatError::ProjectInvalid);
            }
        }
        for code in [directory.as_deref(), working.as_deref()].into_iter().flatten() {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM directories WHERE directory_code=?1 AND workspace_code=?2 AND archived=0)",
                    params![code, link.workspace_code], |row| row.get(0),
                )
                .map_err(|_| ChatError::StorageFailure)?;
            if !exists {
                return Err(ChatError::DirectoryInvalid);
            }
        }
        let container_changed = moved_to_front || link.project_code != project || link.directory_code != directory;
        link.project_code = project;
        link.directory_code = directory;
        link.working_directory_code = working;
        if container_changed {
            link.sort_order = Some(first_sort_order(&tx, &link.workspace_code).map_err(|_| ChatError::StorageFailure)?);
        }
        update_link(&tx, &link).map_err(|_| ChatError::StorageFailure)?;
        tx.commit().map_err(|_| ChatError::StorageFailure)
    })()
}

/// One private delivery record appended to the session artifact list.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArtifactEntry<'a> {
    run_code: &'a str,
    message_code: &'a str,
    records: &'a [ArtifactRecord],
}

impl SqliteChatRepository {
    /// Called within the goal transaction, so activation and its authorization
    /// mode commit together. Preserve all unrelated product link properties.
    pub(crate) async fn enable_goal_auto_approve(
        host: &FrameworkHost,
        session: &str,
    ) -> Result<(), fw::StateError> {
        let db = host.shared_database().await?;
        let session = session.to_owned();
        db.call(move |connection| {
            connection.execute(
                "UPDATE workspace_session_links SET execution_mode='AUTO_APPROVE', plan_mode=0, updated_at=?2 WHERE session_id=?1",
                params![session, now_ms()],
            )
        }).await.map_err(|error| fw::StateError::Backend(error.to_string()))?;
        Ok(())
    }

    /// Copy the source session's plan row under a new plan identity. The helper
    /// joins the caller's ambient SQLite transaction and never opens its own.
    pub(crate) async fn copy_session_plan_record_in_transaction(
        host: &FrameworkHost,
        source_session_code: &str,
        target_session_code: &str,
        plan_id: &str,
    ) -> Result<Option<SessionPlanMetadata>, ChatError> {
        let db = host.shared_database().await.map_err(chat_error)?;
        let source = source_session_code.to_owned();
        let target = target_session_code.to_owned();
        let plan_id = plan_id.to_owned();
        db.call(move |c| -> rusqlite::Result<Option<SessionPlanMetadata>> {
            let Some(plan) = load_session_plan_row(c, &source)? else {
                return Ok(None);
            };
            let now = now_ms();
            c.execute(
                "INSERT INTO chat_session_plans(
                    session_id, plan_id, title, summary, status, revision, relative_path,
                    content_sha256, byte_size, last_run_code, approved_revision, approved_at,
                    created_at, updated_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?13)",
                params![
                    target,
                    plan_id,
                    plan.title,
                    plan.summary,
                    match plan.status {
                        SessionPlanStatus::Draft => "DRAFT",
                        SessionPlanStatus::Approved => "APPROVED",
                        SessionPlanStatus::Superseded => "SUPERSEDED",
                    },
                    plan.revision,
                    plan.relative_path,
                    plan.content_sha256,
                    millis(plan.byte_size),
                    plan.last_run_code,
                    plan.approved_revision,
                    plan.approved_at.as_deref().map(timestamp_to_millis),
                    now,
                ],
            )?;
            load_session_plan_row(c, &target)
        })
        .await
        .map_err(|_| ChatError::StorageFailure)
    }

    pub fn connect(database_url: &str) -> Result<Self, ChatError> {
        let host = if database_url == ":memory:" {
            FrameworkHost::temporary(None)
        } else {
            Ok(FrameworkHost::persistent(database_url, None))
        }
        .map_err(|_| ChatError::StorageFailure)?;
        Self::with_host(host)
    }
    pub fn with_host(host: FrameworkHost) -> Result<Self, ChatError> {
        blocking(async {
            host.storage_framework()
                .await
                .map_err(|_| ChatError::StorageFailure)?;
            host.shared_database()
                .await
                .map_err(chat_error)?
                .call(|c| super::schema::initialize_business(c))
                .await
                .map_err(|_| ChatError::StorageFailure)?;
            Ok(Self { host })
        })
    }
    fn delete_session_internal(
        &mut self,
        id: &str,
        heartbeat_retention: bool,
    ) -> Result<(), ChatError> {
        blocking(self.delete_session_records(id, heartbeat_retention))
    }
    async fn delete_session_records(
        &self,
        id: &str,
        heartbeat_retention: bool,
    ) -> Result<(), ChatError> {
        let started = std::time::Instant::now();
        let link = self.link(id).await?;
        let user_code = link.user_code.clone();
        let db = self.host.shared_database().await.map_err(chat_error)?;
        let sessions = self
            .framework()
            .await?
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?;
        let code = id.to_owned();
        // Staged before the business rows disappear so a failed rename still
        // rolls the whole deletion back; the slow content removal runs after
        // commit, off the request path and outside the write transaction.
        let mut staged = None;
        let result = db.transaction(async {
                let record=sessions.get(id).await?;
                if heartbeat_retention && record.status!=fw::SessionStatus::Archived {return Err(fw::StateError::Invalid("session must be archived".into()));}
                if self.framework().await.map_err(|e|fw::StateError::Backend(e.to_string()))?.goals().map_err(|e|fw::StateError::Backend(e.to_string()))?.active(id).await?.is_some_and(|goal| goal.status == fw::GoalStatus::Active) {
                    return Err(fw::StateError::Busy);
                }
                let guard_code = code.clone();
                let blocked = db.call(move |c| c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM assistant_sessions s WHERE s.session_code=?1 AND s.purpose='Heartbeat' AND (
                        EXISTS(SELECT 1 FROM assistant_events e WHERE (e.session_code=s.session_code OR e.event_id=s.correlation_key) AND (e.source!='Heartbeat' OR e.status IN ('Queued','Running','AwaitingInput')))
                        OR EXISTS(SELECT 1 FROM tasks t WHERE t.work_session_code=s.session_code)
                        OR EXISTS(SELECT 1 FROM collaboration_threads t WHERE t.session_id=s.session_code)
                        OR EXISTS(SELECT 1 FROM assistant_work_changes w WHERE w.session_code=s.session_code AND w.resolved_at IS NULL)))",
                    [&guard_code], |r| r.get::<_, bool>(0),
                )).await.map_err(|e|fw::StateError::Backend(e.to_string()))?;
                if blocked { return Err(fw::StateError::Busy); }
                if heartbeat_retention {
                    let guard_code = code.clone();
                    // Retention ranks heartbeat sessions by record creation
                    // time; the shared helper decides it in Rust.
                    let expired = db.call(move |c| super::assistant_repository::heartbeat_session_expired(c, &guard_code)).await.map_err(|e|fw::StateError::Backend(e.to_string()))?;
                    if !expired { return Err(fw::StateError::Busy); }
                }
                sessions.delete(id).await?;
                db.call(move|c| {
                    // Historical traces, logs and statistics have their own retention
                    // policy and are independent of the chat session lifecycle.
                    c.execute("DELETE FROM assistant_events WHERE source='Heartbeat' AND EXISTS(SELECT 1 FROM assistant_sessions s WHERE s.session_code=?1 AND s.purpose='Heartbeat' AND (assistant_events.session_code=s.session_code OR assistant_events.event_id=s.correlation_key))",[&code])?;
                    c.execute("DELETE FROM assistant_sessions WHERE session_code=?1 AND purpose='Heartbeat'",[&code])?;
                    c.execute("DELETE FROM resource_chat_session_attachments WHERE session_code=?1",[&code])?;
                    c.execute("DELETE FROM chat_session_auto_model_routes WHERE session_code=?1",[&code])?;
                    c.execute("DELETE FROM provider_model_run_snapshots WHERE session_code=?1",[&code])?;
                    c.execute("DELETE FROM context_snapshot_blobs WHERE session_code=?1",[&code])?;
                    c.execute("DELETE FROM context_snapshots WHERE session_id=?1",[&code])?;
                    c.execute("UPDATE automation_execution_records SET session_code=NULL WHERE session_code=?1",[&code])?;
                    c.execute("UPDATE task_execution_records SET session_code=NULL WHERE session_code=?1",[&code])?;
                    c.execute("DELETE FROM external_session_imports WHERE tron_session_code=?1",[&code])?;
                    c.execute("DELETE FROM chat_session_plans WHERE session_id=?1",[&code])?;
                    c.execute("DELETE FROM workspace_session_links WHERE session_id=?1",[&code])?;
                    Ok::<_,rusqlite::Error>(())
                }).await.map_err(|e|fw::StateError::Backend(e.to_string()))?;
                staged = Some(
                    self.host
                        .stage_session_working_directories(vec![(id.to_owned(), user_code.clone())])
                        .await
                        .map_err(fw::StateError::Backend)?,
                );
                Ok(())
            }).await.map_err(chat_error);
        if result.is_ok()
            && let Some(staged) = staged.take()
        {
            staged.commit_detached();
        }
        tracing::debug!(
            session_code = id,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "chat session rows deleted"
        );
        result
    }
    pub(crate) async fn ensure_run_session(
        host: &FrameworkHost,
        context: &crate::domain::agent::AgentRunContext,
    ) -> Result<(), ChatError> {
        host.shared_database()
            .await
            .map_err(chat_error)?
            .call(|c| super::schema::initialize_business(c))
            .await
            .map_err(|_| ChatError::StorageFailure)?;
        let repository = Self { host: host.clone() };
        let id = context
            .conversation_code
            .as_deref()
            .unwrap_or(&context.run_code);
        match repository.session(id).await {
            Ok(session) => {
                if session.workspace_code != context.workspace_code {
                    return Err(ChatError::SessionNotFound);
                }
                if session.status != ChatSessionStatus::Active {
                    return Err(ChatError::SessionArchived);
                }
                return Ok(());
            }
            // A missing conversation is materialized lazily: explicit
            // conversation codes and run-scoped temp sessions share the same
            // creation path, bound to the already validated run workspace.
            Err(ChatError::SessionNotFound) => {}
            Err(error) => return Err(error),
        }
        let mut record = fw::SessionRecord::new("临时运行");
        record.id = id.into();
        let link = Link {
            session_id: id.to_owned(),
            link_id: 0,
            workspace_code: context.workspace_code.clone(),
            project_code: None,
            directory_code: None,
            working_directory_code: None,
            user_code: context.user_code.clone(),
            task_code: context.execution_scope.task_code.clone(),
            source_type: ChatSessionSourceType::Manual,
            source_code: None,
            agent_code: context
                .short_term_memory
                .as_ref()
                .and_then(|m| m.agent_code.clone()),
            execution_mode: context.tool_execution_mode,
            plan_mode: false,
            sort_order: None,
        };
        let db = host.shared_database().await.map_err(chat_error)?;
        let sessions = repository
            .framework()
            .await?
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?;
        db.transaction(async {
            sessions.create(record).await?;
            db.call(move |c| insert_link(c, &link, None))
            .await
            .map_err(|e| fw::StateError::Backend(e.to_string()))?;
            Ok(())
        })
        .await
        .map_err(chat_error)
    }
    async fn framework(&self) -> Result<eliteforge_agent_framework::Framework, ChatError> {
        self.host
            .storage_framework()
            .await
            .map_err(|_| ChatError::StorageFailure)
    }
    async fn link(&self, id: &str) -> Result<Link, ChatError> {
        let id = id.to_owned();
        self.host
            .shared_database()
            .await
            .map_err(chat_error)?
            .call_read(move |c| {
                c.query_row(&link_query("WHERE session_id=?1"), [id], link_row)
                    .optional()
            })
            .await
            .map_err(|_| ChatError::StorageFailure)?
            .ok_or(ChatError::SessionNotFound)
    }
    /// Links selected by `clause`, whose `?n` placeholders are bound positionally
    /// by `parameters`.
    async fn links(
        &self,
        clause: &str,
        parameters: Vec<rusqlite::types::Value>,
    ) -> Result<Vec<Link>, ChatError> {
        let sql = link_query(clause);
        self.host
            .shared_database()
            .await
            .map_err(chat_error)?
            .call_read(move |c| -> Result<Vec<Link>, ChatError> {
                let mut statement = c.prepare(&sql).map_err(|_| ChatError::StorageFailure)?;
                statement
                    .query_map(rusqlite::params_from_iter(parameters), link_row)
                    .map_err(|_| ChatError::StorageFailure)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|_| ChatError::StorageFailure)
            })
            .await
            .map_err(|_| ChatError::StorageFailure)
    }
    /// Links of the given sessions ordered by session code; unknown codes are absent.
    async fn links_by_codes(&self, codes: &[String]) -> Result<Vec<Link>, ChatError> {
        if codes.is_empty() {
            return Ok(Vec::new());
        }
        let list = InList::new(1, codes.iter().map(String::as_str));
        let clause = format!(
            "WHERE session_id IN ({}) ORDER BY session_id",
            list.placeholders()
        );
        self.links(&clause, list.into_values()).await
    }
    async fn session(&self, id: &str) -> Result<ChatSession, ChatError> {
        let link = self
            .links_by_codes(std::slice::from_ref(&id.to_owned()))
            .await?
            .into_iter()
            .next()
            .ok_or(ChatError::SessionNotFound)?;
        self.project(vec![link])
            .await?
            .into_iter()
            .next()
            .ok_or(ChatError::SessionNotFound)
    }
    /// Assemble the session projection in memory from batched store reads:
    /// business link, session record, latest non-summary run and the external
    /// runtime reference. Child runs share ownership, but never replace the
    /// owning chat's run. Links whose session record is gone are skipped.
    async fn project(&self, links: Vec<Link>) -> Result<Vec<ChatSession>, ChatError> {
        if links.is_empty() {
            return Ok(Vec::new());
        }
        let framework = self.framework().await?;
        let sessions = framework
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?;
        let history = framework
            .history()
            .map_err(|_| ChatError::StorageFailure)?;
        let ids: Vec<String> = links.iter().map(|link| link.session_id.clone()).collect();
        let records = sessions.store.get_sessions(&ids).await.map_err(chat_error)?;
        let runs = history
            .latest_non_summary_runs(&ids)
            .await
            .map_err(chat_error)?;
        let references = sessions
            .store
            .read_contexts(&ids, EXTERNAL_REFERENCE_KEY)
            .await
            .map_err(chat_error)?;
        let mut result = Vec::with_capacity(links.len());
        for (((link, record), run), reference) in links.into_iter().zip(records).zip(runs).zip(references) {
            let Some(record) = record else { continue };
            result.push(chat_session(link, record, run, runtime_session_id(reference)));
        }
        Ok(result)
    }
    /// The session must exist and be active before its link is relocated.
    async fn require_active_session(&self, id: &str) -> Result<(), ChatError> {
        match self
            .framework()
            .await?
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?
            .get(id)
            .await
        {
            Ok(record) if record.status == fw::SessionStatus::Active => Ok(()),
            Ok(_) => Err(ChatError::SessionArchived),
            Err(fw::StateError::NotFound) => Err(ChatError::SessionNotFound),
            Err(error) => Err(chat_error(error)),
        }
    }
    async fn relocate_session(
        &self,
        id: &str,
        placement: Placement,
    ) -> Result<(), ChatError> {
        let db = self.host.shared_database().await.map_err(chat_error)?;
        let mut failure: Option<ChatError> = None;
        db.transaction(async {
            if let Err(error) = self.require_active_session(id).await {
                failure = Some(error);
                return Err(fw::StateError::Backend("session relocation rejected".into()));
            }
            let link = match self.link(id).await {
                Ok(link) => link,
                Err(error) => {
                    failure = Some(error);
                    return Err(fw::StateError::Backend("session relocation rejected".into()));
                }
            };
            match db
                .call(move |connection| relocate_link(connection, link, placement))
                .await
            {
                Ok(()) => Ok(()),
                Err(tokio_rusqlite::Error::Error(error)) => {
                    failure = Some(error);
                    Err(fw::StateError::Backend("session relocation rejected".into()))
                }
                Err(_) => {
                    failure = Some(ChatError::StorageFailure);
                    Err(fw::StateError::Backend("session relocation rejected".into()))
                }
            }
        })
        .await
        .map_err(|error| failure.unwrap_or_else(|| chat_error(error)))
    }
    async fn put_context(&self, id: &str, key: &str, value: Value) -> Result<(), ChatError> {
        let s = self
            .framework()
            .await?
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?;
        let expected = s
            .read_context(id, key)
            .await
            .map_err(chat_error)?
            .map(|(revision, _)| revision);
        s.write_context(id, key, expected, value)
            .await
            .map_err(chat_error)?;
        Ok(())
    }
    /// Append one delivery record to the session's private artifact list with
    /// compare-and-set retries, so concurrent runs never drop each other's records.
    async fn append_artifact_entry(&self, session: &str, entry: Value) -> Result<(), ChatError> {
        let sessions = self
            .framework()
            .await?
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?;
        for _ in 0..CONTEXT_RETRY_LIMIT {
            let previous = sessions
                .read_context(session, ARTIFACTS_KEY)
                .await
                .map_err(chat_error)?;
            let mut list: Vec<Value> = previous
                .as_ref()
                .map(|(_, value)| serde_json::from_value(value.clone()))
                .transpose()
                .map_err(|_| ChatError::StorageFailure)?
                .unwrap_or_default();
            list.push(entry.clone());
            match sessions
                .write_context(session, ARTIFACTS_KEY, previous.as_ref().map(|(revision, _)| *revision), Value::Array(list))
                .await
            {
                Ok(_) => return Ok(()),
                Err(fw::StateError::Conflict) => continue,
                Err(error) => return Err(chat_error(error)),
            }
        }
        Err(ChatError::StorageFailure)
    }
    /// Every page of a session's history, oldest page first.
    async fn history_pages(&self, id: &str) -> Result<Vec<fw::SessionHistory>, ChatError> {
        let history = self
            .framework()
            .await?
            .history()
            .map_err(|_| ChatError::StorageFailure)?;
        let mut pages = Vec::new();
        let mut cursor = None;
        loop {
            let page = history
                .read_session(id, fw::HistoryQuery { limit: HISTORY_PAGE, cursor: cursor.take() })
                .await
                .map_err(chat_error)?;
            cursor = page.next_cursor.clone();
            pages.push(page);
            if cursor.is_none() {
                break;
            }
        }
        pages.reverse();
        Ok(pages)
    }
    /// Public messages projected from the Framework history, oldest first.
    async fn history_messages(&self, id: &str, channel: ChatMessageChannel, actor: &str) -> Result<Vec<ChatMessage>, ChatError> {
        Ok(self
            .history_pages(id)
            .await?
            .into_iter()
            .flat_map(|page| page.records.messages)
            .filter_map(|message| chat_message_from_history(message, channel, actor))
            .collect())
    }
    /// Question cards of a session, oldest first: the `ask_user` interactions
    /// of its runs, with the live answer state of the interaction store.
    async fn user_input_requests(&self, id: &str) -> Result<Vec<ChatUserInputRequest>, ChatError> {
        let framework = self.framework().await?;
        let interactions = framework
            .services()
            .map_err(|_| ChatError::StorageFailure)?
            .get::<fw::InteractionStoreService>()
            .ok_or(ChatError::StorageFailure)?;
        let questions: Vec<fw::HistoryInteraction> = self
            .history_pages(id)
            .await?
            .into_iter()
            .flat_map(|page| page.records.interactions)
            .filter(|interaction| interaction.invocation_id.is_none() && is_ask_user(&interaction.presentation))
            .collect();
        if questions.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<fw::RunId> = questions.iter().map(|interaction| interaction.id).collect();
        let records = interactions
            .0
            .find_many(id, &ids)
            .await
            .map_err(chat_error)?;
        let mut views = Vec::new();
        for (interaction, record) in questions.into_iter().zip(records) {
            let Some(record) = record else { continue };
            let mut request = user_input_request(&interaction)?;
            request.session_code = id.to_owned();
            request.status = if record.response.is_some() {
                ChatUserInputRequestStatus::Answered
            } else {
                ChatUserInputRequestStatus::Pending
            };
            request.requested_at = crate::shared::time::timestamp_from_millis(millis(record.created_at_unix_ms));
            request.answered_at = record
                .answered_at_unix_ms
                .map(|value| crate::shared::time::timestamp_from_millis(millis(value)));
            request.answers = user_input_answers(&record.response);
            views.push(request);
        }
        Ok(views)
    }
}

impl ChatRepository for SqliteChatRepository {
    fn validate_annotation_sources(
        &mut self,
        session: &str,
        annotations: &[fw::MessageAnnotation],
    ) -> Result<(), ChatError> {
        if annotations.is_empty() {
            return Ok(());
        }
        blocking(async {
            self.framework()
                .await?
                .history()
                .map_err(|_| ChatError::StorageFailure)?
                .validate_annotation_sources(session, annotations)
                .await
                .map_err(|error| match error {
                    fw::StateError::Invalid(_) => ChatError::AnnotationsInvalid,
                    other => chat_error(other),
                })
        })
    }

    fn session_titles(
        &mut self,
        codes: &[String],
    ) -> Result<Vec<crate::application::chat::ChatSessionTitle>, ChatError> {
        blocking(async {
            Ok(self
                .project(self.links_by_codes(codes).await?)
                .await?
                .into_iter()
                .map(|session| crate::application::chat::ChatSessionTitle {
                    session_code: session.session_code,
                    workspace_code: session.workspace_code,
                    title: session.title,
                })
                .collect())
        })
    }
    fn sessions_by_codes(&mut self, codes: &[String]) -> Result<Vec<ChatSession>, ChatError> {
        blocking(async { self.project(self.links_by_codes(codes).await?).await })
    }
    /// Pending user-input prompts, native approvals, and unapproved plan drafts
    /// per session for sidebar status projection.
    fn pending_interaction_counts(
        &mut self,
        codes: &[String],
    ) -> Result<std::collections::BTreeMap<String, PendingInteractionCounts>, ChatError> {
        use std::collections::BTreeMap;
        if codes.is_empty() {
            return Ok(BTreeMap::new());
        }
        blocking(async {
            let mut result = BTreeMap::<String, PendingInteractionCounts>::new();
            let framework = self.framework().await?;
            let pending = framework
                .history()
                .map_err(|_| ChatError::StorageFailure)?
                .pending_interaction_counts(codes)
                .await
                .map_err(chat_error)?;
            if !pending.is_empty() {
                let interactions = framework
                    .services()
                    .map_err(|_| ChatError::StorageFailure)?
                    .get::<fw::InteractionStoreService>()
                    .ok_or(ChatError::StorageFailure)?;
                for (session, _) in pending {
                    let records = interactions
                        .0
                        .pending(&session)
                        .await
                        .map_err(chat_error)?;
                    let mut input_count = 0usize;
                    let mut approval_count = 0usize;
                    for record in &records {
                        match record.request.kind {
                            fw::InteractionKind::Approval { .. } => approval_count += 1,
                            fw::InteractionKind::Input => input_count += 1,
                        }
                    }
                    if input_count > 0 || approval_count > 0 {
                        let entry = result.entry(session).or_default();
                        entry.input = u32::try_from(input_count)
                            .map_err(|_| ChatError::StorageFailure)?;
                        entry.approval = u32::try_from(approval_count)
                            .map_err(|_| ChatError::StorageFailure)?;
                    }
                }
            }
            let list = InList::new(1, codes.iter().map(String::as_str));
            let sql = format!(
                "SELECT session_id FROM chat_session_plans WHERE status = 'DRAFT' AND session_id IN ({})",
                list.placeholders()
            );
            let values = list.into_values();
            let draft_sessions = self
                .host
                .shared_database()
                .await
                .map_err(chat_error)?
                .call_read(move |c| -> Result<Vec<String>, ChatError> {
                    let mut statement = c.prepare(&sql).map_err(|_| ChatError::StorageFailure)?;
                    statement
                        .query_map(rusqlite::params_from_iter(values), |row| row.get::<_, String>(0))
                        .map_err(|_| ChatError::StorageFailure)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| ChatError::StorageFailure)
                })
                .await
                .map_err(|_| ChatError::StorageFailure)?;
            for session in draft_sessions {
                result.entry(session).or_default().draft_plan = true;
            }
            Ok(result)
        })
    }
    fn create_session(&mut self, session: &ChatSession) -> Result<(), ChatError> {
        let future = self.create_session_future(session.clone());
        blocking(future)
    }
    fn create_session_future(&mut self, session: ChatSession) -> CreateSessionFuture {
        let mut record = fw::SessionRecord::new(&session.title);
        record.id = session.session_code.clone();
        let link = Link::from_session(&session);
        let id = record.id.clone();
        let host = self.host.clone();
        Box::pin(async move {
            let db = host.shared_database().await.map_err(chat_error)?;
            let sessions = host
                .storage_framework()
                .await
                .map_err(|_| ChatError::StorageFailure)?
                .sessions()
                .map_err(|_| ChatError::StorageFailure)?;
            db.transaction(async {
                sessions.create(record).await?;
                db.call(move |c| -> rusqlite::Result<()> {
                    if let Some(directory) = link.directory_code.as_deref() {
                        let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM directories WHERE directory_code=?1 AND workspace_code=?2 AND archived=0)", params![directory, link.workspace_code], |row| row.get(0))?;
                        if !exists { return Err(rusqlite::Error::InvalidQuery); }
                    }
                    if let Some(directory) = link.working_directory_code.as_deref() {
                        let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM directories WHERE directory_code=?1 AND workspace_code=?2 AND archived=0)", params![directory, link.workspace_code], |row| row.get(0))?;
                        if !exists { return Err(rusqlite::Error::InvalidQuery); }
                        if let Some(project) = link.project_code.as_deref() {
                            let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM projects WHERE project_code=?1 AND workspace_code=?2 AND status='ACTIVE')", params![project, link.workspace_code], |row| row.get(0))?;
                            if !exists { return Err(rusqlite::Error::InvalidQuery); }
                            c.execute("INSERT INTO topic_memos(project_code,notes,revision) VALUES (?1,'',0) ON CONFLICT(project_code) DO NOTHING", [project])?;
                            let reference = format!("TOPIC-REF-{id}");
                            let inserted = c.execute("INSERT INTO topic_references(reference_code,project_code,kind,target_code,connection_code,label,url) SELECT ?1,?2,'Directory',directory_code,'',display_name,NULL FROM directories WHERE directory_code=?3 ON CONFLICT(project_code,kind,target_code,connection_code) DO NOTHING", params![reference, project, directory])?;
                            if inserted != 0 { c.execute("UPDATE topic_memos SET revision=revision+1 WHERE project_code=?1", [project])?; }
                        }
                    }
                    insert_link(c, &link, Some(first_sort_order(c, &link.workspace_code)?))?;
                    Ok(())
                }).await.map_err(|e|fw::StateError::Backend(e.to_string()))?; Ok(())
            }).await.map_err(chat_error)
        })
    }
    fn delete_session(&mut self, id: &str) -> Result<(), ChatError> {
        self.delete_session_internal(id, false)
    }
    fn delete_expired_heartbeat_session(&mut self, id: &str) -> Result<(), ChatError> {
        self.delete_session_internal(id, true)
    }
    fn cancel_inactive_session_runs(&mut self, session_codes: &[String]) -> Result<usize, ChatError> {
        let mut seeds: Vec<String> = Vec::with_capacity(session_codes.len());
        let mut seen = std::collections::BTreeSet::new();
        for code in session_codes {
            let trimmed = code.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
                seeds.push(trimmed.to_owned());
            }
        }
        if seeds.is_empty() {
            return Ok(0);
        }
        blocking(async {
            let f = self.framework().await?;
            let db = self.host.shared_database().await.map_err(chat_error)?;
            db.transaction(async {
                let identities = db
                    .call(move |c| -> rusqlite::Result<Vec<String>> {
                        let mut identities = seeds.clone();
                        let mut frontier = seeds;
                        while !frontier.is_empty() {
                            let list = InList::new(1, frontier.iter().map(String::as_str));
                            let sql = format!(
                                "SELECT id FROM ef_sessions WHERE deleted_at_ms IS NULL AND owner_session_id IN ({})",
                                list.placeholders()
                            );
                            let mut query = c.prepare(&sql)?;
                            let children = query
                                .query_map(list.params(), |row| row.get::<_, String>(0))?
                                .collect::<Result<Vec<_>, _>>()?;
                            frontier = children
                                .into_iter()
                                .filter(|id| !identities.contains(id))
                                .collect();
                            identities.extend(frontier.iter().cloned());
                        }
                        Ok(identities)
                    })
                    .await
                    .map_err(|e| fw::StateError::Backend(e.to_string()))?;

                if let Ok(goals) = f.goals() {
                    for id in &identities {
                        if let Some(mut goal) = goals.active(id).await?
                            && goal.status == fw::GoalStatus::Active
                        {
                            let revision = goal.revision;
                            goal.status = fw::GoalStatus::Cancelled;
                            goal.reason = Some("session_stopped".into());
                            goal.updated_at_ms = fw::lifecycle_time_ms();
                            goals.update(goal, revision).await?;
                        }
                    }
                }

                db.call(move |c| -> rusqlite::Result<usize> {
                    let id_list = InList::new(1, identities.iter().map(String::as_str));
                    let id_p = id_list.placeholders();
                    let run_ids: Vec<String> = {
                        let sql = format!(
                            "SELECT id FROM ef_runs WHERE (session_id IN ({id_p}) OR owner_session_id IN ({id_p})) AND status IN ('RUNNING', 'WAITING')"
                        );
                        let mut query = c.prepare(&sql)?;
                        query
                            .query_map(id_list.params(), |row| row.get::<_, String>(0))?
                            .collect::<Result<Vec<_>, _>>()?
                    };
                    if !run_ids.is_empty() {
                        let now = chrono::Utc::now().timestamp_millis();
                        let runs = InList::new(1, run_ids.iter().map(String::as_str));
                        let p = runs.placeholders();
                        let now_idx = run_ids.len() + 1;
                        let mut with_now: Vec<rusqlite::types::Value> = run_ids
                            .iter()
                            .cloned()
                            .map(rusqlite::types::Value::Text)
                            .collect();
                        with_now.push(rusqlite::types::Value::Integer(now));
                        c.execute(
                            &format!(
                                "UPDATE ef_runs SET status='CANCELLED', finished_at_ms=COALESCE(finished_at_ms, ?{now_idx}), lease_owner=NULL, lease_until_ms=0 WHERE id IN ({p})"
                            ),
                            rusqlite::params_from_iter(with_now.iter().cloned()),
                        )?;
                        c.execute(
                            &format!("DELETE FROM ef_run_checkpoints WHERE run_id IN ({p})"),
                            runs.params(),
                        )?;
                        c.execute(
                            &format!(
                                "UPDATE ef_interactions SET status='CLOSED' WHERE run_id IN ({p}) AND status='PENDING' AND answered_at_ms IS NULL"
                            ),
                            runs.params(),
                        )?;
                        c.execute(
                            &format!(
                                "UPDATE ef_messages SET status='Interrupted' WHERE run_id IN ({p}) AND status='Running'"
                            ),
                            runs.params(),
                        )?;
                        c.execute(
                            &format!(
                                "UPDATE ef_run_steps SET status='Interrupted', finished_at_ms=?{now_idx} WHERE run_id IN ({p}) AND status='Running'"
                            ),
                            rusqlite::params_from_iter(with_now),
                        )?;
                        c.execute(
                            &format!(
                                "UPDATE ef_tool_calls SET status='Unknown' WHERE run_id IN ({p}) AND status='Running'"
                            ),
                            runs.params(),
                        )?;
                        let ver_idx = identities.len() + 1;
                        let ts_idx = identities.len() + 2;
                        let mut session_params: Vec<rusqlite::types::Value> = identities
                            .iter()
                            .cloned()
                            .map(rusqlite::types::Value::Text)
                            .collect();
                        session_params.push(rusqlite::types::Value::Text(
                            fw::RunId::new_v4().to_string(),
                        ));
                        session_params.push(rusqlite::types::Value::Integer(now));
                        c.execute(
                            &format!(
                                "UPDATE ef_sessions SET history_version=?{ver_idx}, context_revision=context_revision+1, updated_at_ms=?{ts_idx} WHERE id IN ({id_p}) AND deleted_at_ms IS NULL"
                            ),
                            rusqlite::params_from_iter(session_params),
                        )?;
                    }
                    c.execute(
                        &format!(
                            "UPDATE ef_branches SET lease_owner=NULL, lease_until_ms=0 WHERE session_id IN ({id_p}) AND (lease_owner IS NOT NULL OR lease_until_ms > 0)"
                        ),
                        id_list.params(),
                    )?;
                    Ok(run_ids.len())
                })
                .await
                .map_err(|e| fw::StateError::Backend(e.to_string()))
            })
            .await
            .map_err(chat_error)
        })
    }
    fn list_sessions_scoped(
        &mut self,
        workspace: Option<&str>,
        source: Option<ChatSessionSourceType>,
    ) -> Result<Vec<ChatSession>, ChatError> {
        let parameters = vec![
            text(workspace.map(str::to_owned)),
            source.map(encode_code).unwrap_or(rusqlite::types::Value::Null),
        ];
        blocking(async {
            self.framework().await?;
            let links = self
                .links(
                    "WHERE (?1 IS NULL OR workspace_code=?1) AND (?2 IS NULL OR source_type=?2) ORDER BY session_id",
                    parameters,
                )
                .await?;
            let mut result = self.project(links).await?;
            result.sort_by(compare_session_order);
            Ok(result)
        })
    }
    fn session_codes_by_workspaces(
        &mut self,
        workspace_codes: &[String],
    ) -> Result<Vec<String>, ChatError> {
        if workspace_codes.is_empty() {
            return Ok(Vec::new());
        }
        let list = InList::new(1, workspace_codes.iter().map(String::as_str));
        let sql = format!(
            "SELECT session_id FROM workspace_session_links WHERE workspace_code IN ({}) ORDER BY session_id",
            list.placeholders()
        );
        let parameters = list.into_values();
        blocking(async {
            self.host.shared_database().await.map_err(chat_error)?
                .call_read(move |c| -> Result<Vec<String>, ChatError> {
                    let mut statement = c.prepare(&sql).map_err(|_| ChatError::StorageFailure)?;
                    statement
                        .query_map(rusqlite::params_from_iter(parameters), |row| row.get::<_, String>(0))
                        .map_err(|_| ChatError::StorageFailure)?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| ChatError::StorageFailure)
                })
                .await
                .map_err(|_| ChatError::StorageFailure)
        })
    }

    /// Management listing filters business links in SQL and completes the
    /// session status, title search, ordering and paging in memory from the
    /// batched session projection.
    fn list_managed_sessions(
        &mut self,
        workspace_code: Option<&str>,
        status: Option<ChatSessionStatus>,
        source_type: Option<crate::application::chat::ChatSessionManagementSourceFilter>,
        search: Option<&str>,
        offset: u32,
        limit: u32,
    ) -> Result<(Vec<ChatSession>, u64), ChatError> {
        use crate::application::chat::ChatSessionManagementSourceFilter;
        let source_clause = match source_type {
            None => "",
            Some(ChatSessionManagementSourceFilter::Manual) => {
                "AND source_type='MANUAL' AND coalesce(project_code,'')='' AND coalesce(directory_code,'')=''"
            }
            Some(ChatSessionManagementSourceFilter::Topic) => {
                "AND source_type='MANUAL' AND coalesce(project_code,'')<>''"
            }
            Some(ChatSessionManagementSourceFilter::Workspace) => {
                "AND source_type='MANUAL' AND coalesce(project_code,'')='' AND coalesce(directory_code,'')<>''"
            }
            Some(ChatSessionManagementSourceFilter::Task) => "AND source_type='TASK'",
            Some(ChatSessionManagementSourceFilter::Automation) => "AND source_type='AUTOMATION'",
            Some(ChatSessionManagementSourceFilter::Terminal) => "AND source_type='TERMINAL'",
            Some(ChatSessionManagementSourceFilter::PackPage) => "AND source_type='PACK_PAGE'",
        };
        let clause = format!("WHERE (?1 IS NULL OR workspace_code=?1) {source_clause} ORDER BY session_id");
        let parameters = vec![text(workspace_code.map(str::to_owned))];
        let search = search.map(|search| search.trim().to_lowercase()).filter(|search| !search.is_empty());
        blocking(async {
            self.framework().await?;
            let links = self.links(&clause, parameters).await?;
            let mut items = Vec::new();
            for session in self.project(links).await? {
                if hidden_source(session.source_code.as_deref())
                    || status.is_some_and(|status| session.status != status)
                    || search.as_ref().is_some_and(|search| !session.title.to_lowercase().contains(search))
                {
                    continue;
                }
                items.push(session);
            }
            items.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| b.session_code.cmp(&a.session_code)));
            let total = items.len() as u64;
            let page = items
                .into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect();
            Ok((page, total))
        })
    }
    fn get_session(&mut self, id: &str) -> Result<ChatSession, ChatError> {
        blocking(self.session(id))
    }
    fn find_source_session(
        &mut self,
        user: &str,
        source: &str,
    ) -> Result<Option<ChatSession>, ChatError> {
        let parameters = vec![text(Some(user.to_owned())), text(Some(source.to_owned()))];
        blocking(async {
            self.framework().await?;
            let links = self
                .links("WHERE user_code=?1 AND source_code=?2 ORDER BY session_id", parameters)
                .await?;
            Ok(self
                .project(links)
                .await?
                .into_iter()
                .find(|session| session.status == ChatSessionStatus::Active))
        })
    }
    fn update_session_status(
        &mut self,
        id: &str,
        status: ChatSessionStatus,
        _at: &str,
    ) -> Result<(), ChatError> {
        blocking(async {
            let link = self.link(id).await?;
            let f = self.framework().await?;
            let s = f.sessions().map_err(|_| ChatError::StorageFailure)?;
            let db = self.host.shared_database().await.map_err(chat_error)?;
            let mut topic_name_conflict = false;
            db.transaction(async {
                if status == ChatSessionStatus::Archived {
                    if f.goals()
                        .map_err(|e| fw::StateError::Backend(e.to_string()))?
                        .active(id)
                        .await?
                        .is_some_and(|goal| goal.status == fw::GoalStatus::Active)
                    {
                        return Err(fw::StateError::Busy);
                    }
                    s.archive(id).await?;
                } else {
                    if let Some(project_code) = link.project_code {
                        let workspace_code = link.workspace_code.clone();
                        let changed = db.call(move |c| -> rusqlite::Result<Option<usize>> {
                            let existing: Option<(String, String)> = c.query_row("SELECT name, status FROM projects WHERE project_code=?1 AND workspace_code=?2", params![project_code, workspace_code], |row| Ok((row.get(0)?, row.get(1)?))).optional()?;
                            let Some((name, project_status)) = existing else { return Ok(Some(0)); };
                            if super::project_repository::active_name_exists(c, &workspace_code, &name, &project_code)? {
                                return Ok(None);
                            }
                            if project_status == "ARCHIVED" {
                                let first_order: i64 = c.query_row(
                                    "SELECT COALESCE(MIN(sort_order), 65536) - 65536 FROM projects WHERE workspace_code=?1 AND status='ACTIVE'",
                                    [&workspace_code],
                                    |row| row.get(0),
                                )?;
                                c.execute("UPDATE projects SET status='ACTIVE',archived_at=NULL,sort_order=?3 WHERE project_code=?1 AND workspace_code=?2", params![project_code, workspace_code, first_order]).map(Some)
                            } else {
                                Ok(Some(1))
                            }
                        }).await.map_err(|error| fw::StateError::Backend(error.to_string()))?;
                        match changed {
                            None => { topic_name_conflict = true; return Err(fw::StateError::Conflict); }
                            Some(0) => return Err(fw::StateError::NotFound),
                            Some(_) => {}
                        }
                    }
                    if let Some(directory_code) = link.directory_code {
                        let workspace_code = link.workspace_code.clone();
                        let changed = db.call(move |c| -> rusqlite::Result<usize> {
                            let archived_state: Option<i64> = c.query_row(
                                "SELECT archived FROM directories WHERE directory_code=?1 AND workspace_code=?2",
                                params![directory_code, workspace_code],
                                |row| row.get(0),
                            ).optional()?;
                            match archived_state {
                                None => Ok(0),
                                Some(0) => Ok(1),
                                Some(_) => {
                                    let first_order: i64 = c.query_row(
                                        "SELECT COALESCE(MIN(sort_order), 65536) - 65536 FROM directories WHERE workspace_code=?1 AND archived=0",
                                        [&workspace_code],
                                        |row| row.get(0),
                                    )?;
                                    c.execute(
                                        "UPDATE directories SET archived=0,sort_order=?3 WHERE directory_code=?1 AND workspace_code=?2",
                                        params![directory_code, workspace_code, first_order],
                                    )
                                }
                            }
                        })
                            .await.map_err(|error| fw::StateError::Backend(error.to_string()))?;
                        if changed == 0 { return Err(fw::StateError::NotFound); }
                    }
                    s.restore(id).await?;
                    let session_id = id.to_owned();
                    let workspace_code = link.workspace_code.clone();
                    db.call(move |c| -> rusqlite::Result<()> {
                        let first_order: i64 = first_sort_order(c, &workspace_code)?;
                        c.execute(
                            "UPDATE workspace_session_links SET sort_order=?2 WHERE session_id=?1",
                            params![session_id, first_order],
                        )?;
                        Ok(())
                    })
                    .await
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?;
                }
                Ok(())
            })
            .await
            .map_err(|error| if topic_name_conflict { ChatError::ProjectNameConflict } else { chat_error(error) })?;
            Ok(())
        })
    }
    fn update_session_settings(
        &mut self,
        id: &str,
        title: Option<&str>,
        execution_mode: Option<crate::domain::agent::ToolExecutionMode>,
        plan_mode: Option<bool>,
        _at: &str,
    ) -> Result<(), ChatError> {
        blocking(async {
            let db = self.host.shared_database().await.map_err(chat_error)?;
            let sessions = self
                .framework()
                .await?
                .sessions()
                .map_err(|_| ChatError::StorageFailure)?;
            db.transaction(async {
                let link = self.link(id).await
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?;
                if execution_mode.is_some() || plan_mode.is_some() {
                    let goal = self.framework().await
                        .map_err(|error| fw::StateError::Backend(error.to_string()))?
                        .goals().map_err(|error| fw::StateError::Backend(error.to_string()))?
                        .active(id).await?;
                    use crate::domain::agent::ToolExecutionMode;
                    let (policy, planned) = link.execution_mode.split_plan(link.plan_mode);
                    let (execution_mode, plan_mode) = if goal.is_some_and(|goal| goal.status == fw::GoalStatus::Active) {
                        (ToolExecutionMode::AutoApprove, false)
                    } else if execution_mode == Some(ToolExecutionMode::Plan) {
                        (policy, true)
                    } else {
                        (execution_mode.unwrap_or(policy), plan_mode.unwrap_or(planned))
                    };
                    let code = id.to_owned();
                    db.call(move |connection| {
                        connection.execute(
                            "UPDATE workspace_session_links SET execution_mode=?2, plan_mode=?3, updated_at=?4 WHERE session_id=?1",
                            params![code, encode_code(execution_mode), i64::from(plan_mode), now_ms()],
                        )
                    }).await.map_err(|error| fw::StateError::Backend(error.to_string()))?;
                }
                let mut record = sessions.get(id).await?;
                let expected = record.revision;
                if let Some(title) = title {
                    record.title = title.into();
                }
                sessions.update(record, expected).await?;
                Ok(())
            }).await.map_err(chat_error)
        })
    }
    fn update_session_location(
        &mut self,
        id: &str,
        project_code: Option<&str>,
        directory_code: Option<&str>,
        working_directory_code: Option<&str>,
    ) -> Result<(), ChatError> {
        blocking(async {
            self.relocate_session(
                id,
                Placement::Within {
                    project: project_code.map(str::to_owned),
                    directory: directory_code.map(str::to_owned),
                    working: working_directory_code.map(str::to_owned),
                },
            )
            .await
        })
    }
    fn container_snapshot(
        &mut self,
        container: &ChatContainer,
    ) -> Result<ChatContainerSnapshot, ChatError> {
        blocking(self.read_container_snapshot(container))
    }
    fn reorder_sessions(
        &mut self,
        workspace_code: &str,
        session_codes: &[String],
    ) -> Result<(), ChatError> {
        let workspace_code = workspace_code.to_owned();
        let session_codes = session_codes.to_vec();
        blocking(async {
            let db = self.host.shared_database().await.map_err(chat_error)?;
            let links = self
                .links("WHERE workspace_code=?1 ORDER BY session_id", vec![text(Some(workspace_code.clone()))])
                .await?;
            let records = self
                .framework()
                .await?
                .sessions()
                .map_err(|_| ChatError::StorageFailure)?
                .store
                .get_sessions(&links.iter().map(|link| link.session_id.clone()).collect::<Vec<_>>())
                .await
                .map_err(chat_error)?;
            let mut rows: Vec<(Link, i64)> = links
                .into_iter()
                .zip(records)
                .filter_map(|(link, record)| {
                    let record = record?;
                    (record.status == fw::SessionStatus::Active).then_some((link, millis(record.updated_at_ms)))
                })
                .collect();
            // The container lists in sidebar order; ties break on the newest
            // update and then the session code, exactly like the listing.
            rows.sort_by(|(a, a_updated), (b, b_updated)| {
                match (a.sort_order, b.sort_order) {
                    (Some(left), Some(right)) => left.cmp(&right),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                }
                .then_with(|| b_updated.cmp(a_updated))
                .then_with(|| b.session_id.cmp(&a.session_id))
            });
            let by_id: std::collections::HashMap<&str, &Link> = rows.iter().map(|(link, _)| (link.session_id.as_str(), link)).collect();
            let Some(first_code) = session_codes.first() else {
                return Ok(());
            };
            let first = *by_id
                .get(first_code.as_str())
                .ok_or(ChatError::SessionNotFound)?;
            if !first.movable() {
                return Err(ChatError::SessionOrderInvalid);
            }
            let target_project = first.project_code.as_deref();
            let target_directory = first.directory_code.as_deref();
            let in_container = |link: &Link| {
                link.movable()
                    && link.project_code.as_deref() == target_project
                    && link.directory_code.as_deref() == target_directory
            };
            for code in &session_codes {
                let row = by_id
                    .get(code.as_str())
                    .copied()
                    .ok_or(ChatError::SessionNotFound)?;
                if !in_container(row) {
                    return Err(ChatError::SessionOrderInvalid);
                }
            }
            let current: Vec<(String, Option<i64>)> = rows
                .iter()
                .filter(|(link, _)| in_container(link))
                .map(|(link, _)| (link.session_id.clone(), link.sort_order))
                .collect();
            let updates = super::sort_order::compute_sort_order_updates(&current, &session_codes)
                .ok_or(ChatError::SessionOrderInvalid)?;
            if updates.is_empty() {
                return Ok(());
            }
            db.call(move |connection| {
                let mut statement = connection
                    .prepare("UPDATE workspace_session_links SET sort_order=?2 WHERE session_id=?1 AND workspace_code=?3")
                    .map_err(|_| ChatError::StorageFailure)?;
                for (session_id, sort_order) in updates {
                    statement
                        .execute(params![session_id, sort_order, workspace_code])
                        .map_err(|_| ChatError::StorageFailure)?;
                }
                Ok::<_, ChatError>(())
            })
            .await
            .map_err(|_| ChatError::StorageFailure)?;
            Ok(())
        })
    }
    fn update_managed_session_location(
        &mut self,
        id: &str,
        target_workspace: &str,
        project_code: Option<&str>,
        working_directory_code: Option<&str>,
    ) -> Result<(), ChatError> {
        blocking(async {
            self.relocate_session(
                id,
                Placement::Across {
                    workspace: target_workspace.to_owned(),
                    project: project_code.map(str::to_owned),
                    working: working_directory_code.map(str::to_owned),
                },
            )
            .await
        })
    }
    fn mutate_container(
        &mut self,
        container: &ChatContainer,
        expected: &ChatContainerSnapshot,
        mutation: ContainerMutation,
    ) -> Result<(), ChatError> {
        blocking(self.apply_container_mutation(container, expected, mutation))
    }
    fn update_session_run(
        &mut self,
        id: &str,
        _run: &str,
        _status: &str,
        agent: Option<&str>,
        runtime: Option<&str>,
        _at: &str,
    ) -> Result<(), ChatError> {
        blocking(async {
            let db = self.host.shared_database().await.map_err(chat_error)?;
            let sessions = self
                .framework()
                .await?
                .sessions()
                .map_err(|_| ChatError::StorageFailure)?;
            db.transaction(async {
                let link = self
                    .link(id)
                    .await
                    .map_err(|e| fw::StateError::Backend(e.to_string()))?;
                let agent_changed = agent.is_some_and(|agent| Some(agent) != link.agent_code.as_deref());
                if let Some(agent) = agent {
                    let code = id.to_owned();
                    let agent = agent.to_owned();
                    db.call(move |c| {
                        c.execute(
                            "UPDATE workspace_session_links SET agent_code=?2, updated_at=?3 WHERE session_id=?1",
                            params![code, agent, now_ms()],
                        )
                    })
                    .await
                    .map_err(|e| fw::StateError::Backend(e.to_string()))?;
                }
                if runtime.is_some() || agent_changed {
                    let expected = sessions
                        .read_context(id, EXTERNAL_REFERENCE_KEY)
                        .await?
                        .map(|(revision, _)| revision);
                    sessions
                        .write_context(id, EXTERNAL_REFERENCE_KEY, expected, json!({"sessionId":runtime}))
                        .await?;
                }
                Ok(())
            })
            .await
            .map_err(chat_error)
        })
    }

    fn runtime_session_id(
        &mut self,
        id: &str,
        adapter: &str,
        agent: &str,
    ) -> Result<Option<String>, ChatError> {
        blocking(async {
            self.link(id).await?;
            let key = format!("tron.external/{adapter}/{agent}");
            Ok(self
                .framework()
                .await?
                .sessions()
                .map_err(|_| ChatError::StorageFailure)?
                .read_context(id, &key)
                .await
                .map_err(chat_error)?
                .and_then(|(_, v)| v.as_str().map(str::to_owned)))
        })
    }
    fn upsert_runtime_session(
        &mut self,
        id: &str,
        adapter: &str,
        agent: &str,
        runtime: &str,
        _run: Option<&str>,
        _at: &str,
    ) -> Result<(), ChatError> {
        blocking(self.put_context(
            id,
            &format!("tron.external/{adapter}/{agent}"),
            json!(runtime),
        ))
    }
    /// Messages are Framework history; nothing is journaled separately.
    fn create_message(&mut self, message: &ChatMessage) -> Result<(), ChatError> {
        blocking(async {
            self.link(&message.session_code).await?;
            Ok(())
        })
    }
    fn append_artifacts(
        &mut self,
        session_code: &str,
        run_code: &str,
        message_code: &str,
        records: &[crate::domain::chat::ArtifactRecord],
    ) -> Result<(), ChatError> {
        blocking(async {
            self.link(session_code).await?;
            let entry = serde_json::to_value(ArtifactEntry {
                run_code,
                message_code,
                records,
            })
            .map_err(|_| ChatError::StorageFailure)?;
            self.append_artifact_entry(session_code, entry).await
        })
    }

    fn artifacts_by_session(
        &mut self,
        session_code: &str,
    ) -> Result<
        std::collections::BTreeMap<String, Vec<crate::domain::chat::ArtifactRecord>>,
        ChatError,
    >
    {
        blocking(async {
            self.link(session_code).await?;
            let list = self
                .framework()
                .await?
                .sessions()
                .map_err(|_| ChatError::StorageFailure)?
                .read_context(session_code, ARTIFACTS_KEY)
                .await
                .map_err(chat_error)?
                .and_then(|(_, value)| value.as_array().cloned())
                .unwrap_or_default();
            let mut by_run = std::collections::BTreeMap::new();
            for entry in list {
                let Some(run_code) = entry["runCode"].as_str() else { continue };
                let records: Vec<crate::domain::chat::ArtifactRecord> = serde_json::from_value(entry["records"].clone()).map_err(|_| ChatError::StorageFailure)?;
                by_run.entry(run_code.to_owned()).or_insert_with(Vec::new).extend(records);
            }
            Ok(by_run)
        })
    }

    fn get_session_plan(
        &mut self,
        session_code: &str,
    ) -> Result<Option<SessionPlanMetadata>, ChatError> {
        let code = session_code.to_owned();
        blocking(async {
            let db = self.host.shared_database().await.map_err(chat_error)?;
            db.call_read(move |c| {
                load_session_plan_row(c, &code).map_err(|_| ChatError::StorageFailure)
            })
            .await
            .map_err(|_| ChatError::StorageFailure)
        })
    }

    fn upsert_session_plan(
        &mut self,
        metadata: &SessionPlanMetadata,
    ) -> Result<SessionPlanMetadata, ChatError> {
        let metadata = metadata.clone();
        blocking(async {
            let db = self.host.shared_database().await.map_err(chat_error)?;
            db.call(move |c| {
                upsert_session_plan_row(c, &metadata).map_err(|_| ChatError::StorageFailure)
            })
            .await
            .map_err(|_| ChatError::StorageFailure)
        })
    }

    fn approve_session_plan_and_leave_plan_mode(
        &mut self,
        session_code: &str,
        expected_revision: Option<i64>,
        approved_now_ms: i64,
    ) -> Result<(SessionPlanMetadata, ChatSession), ChatError> {
        let code = session_code.to_owned();
        blocking(async move {
            let db = self.host.shared_database().await.map_err(chat_error)?;
            let failure: std::sync::Mutex<Option<ChatError>> = std::sync::Mutex::new(None);
            let outcome = {
                let failure = &failure;
                let code = code.clone();
                db.transaction(async {
                    let lookup = code.clone();
                    let plan = db
                        .call(move |c| load_session_plan_row(c, &lookup))
                        .await
                        .map_err(|error| fw::StateError::Backend(error.to_string()))?;
                    let Some(plan) = plan else {
                        *failure.lock().unwrap() = Some(ChatError::PlanNotFound);
                        return Err(fw::StateError::Invalid("session plan not found".into()));
                    };
                    if expected_revision.is_some_and(|expected| expected != plan.revision) {
                        *failure.lock().unwrap() = Some(ChatError::PlanRevisionConflict);
                        return Err(fw::StateError::Invalid(
                            "session plan revision changed".into(),
                        ));
                    }
                    let update_code = code.clone();
                    let revision = plan.revision;
                    db.call(move |c| -> rusqlite::Result<()> {
                        c.execute(
                            "UPDATE chat_session_plans SET status='APPROVED', approved_revision=?2, approved_at=?3, updated_at=?3 WHERE session_id=?1",
                            params![update_code, revision, approved_now_ms],
                        )?;
                        c.execute(
                            "UPDATE workspace_session_links SET plan_mode=0, updated_at=?2 WHERE session_id=?1",
                            params![update_code, approved_now_ms],
                        )?;
                        Ok(())
                    })
                    .await
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?;
                    let reload_code = code;
                    let updated = db
                        .call(move |c| load_session_plan_row(c, &reload_code))
                        .await
                        .map_err(|error| fw::StateError::Backend(error.to_string()))?
                        .ok_or_else(|| fw::StateError::Invalid("approved plan disappeared".into()))?;
                    Ok(updated)
                })
                .await
            };
            let captured = failure.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(error) = captured {
                return Err(error);
            }
            let updated = outcome.map_err(chat_error)?;
            let session = self.session(&code).await?;
            Ok((updated, session))
        })
    }

    fn copy_session_plan_record(
        &mut self,
        source_session_code: &str,
        target_session_code: &str,
        plan_id: &str,
    ) -> Result<Option<SessionPlanMetadata>, ChatError> {
        let host = self.host.clone();
        let source = source_session_code.to_owned();
        let target = target_session_code.to_owned();
        let plan_id = plan_id.to_owned();
        blocking(async move {
            SqliteChatRepository::copy_session_plan_record_in_transaction(
                &host,
                &source,
                &target,
                &plan_id,
            )
            .await
        })
    }

    /// Public message list projected from Framework history, oldest first.
    fn list_messages(&mut self, id: &str) -> Result<Vec<ChatMessage>, ChatError> {
        blocking(async {
            let link = self.link(id).await?;
            let channel = if link.source_type == ChatSessionSourceType::Task {
                ChatMessageChannel::TaskAgent
            } else {
                ChatMessageChannel::MainAgent
            };
            let actor = link
                .agent_code
                .as_deref()
                .map(str::trim)
                .filter(|code| !code.is_empty())
                .unwrap_or("main-agent");
            let mut messages = self.history_messages(id, channel, actor).await?;
            for message in &mut messages {
                message.session_code = id.to_owned();
            }
            Ok(messages)
        })
    }
    fn list_user_input_requests(
        &mut self,
        id: &str,
    ) -> Result<Vec<ChatUserInputRequest>, ChatError> {
        blocking(async {
            self.link(id).await?;
            self.user_input_requests(id).await
        })
    }
    /// The Framework interaction is the record; nothing is journaled separately.
    fn create_user_input_request(
        &mut self,
        _request: &ChatUserInputRequest,
    ) -> Result<(), ChatError> {
        Ok(())
    }
}
