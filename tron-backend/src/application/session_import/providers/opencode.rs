use super::types::{
    DiscoveredExternalSession, DiscoveredExternalWorkspace, ImportSourceKind, ImportedTranscript,
    ImportedTurn, ProviderDiscoveryResult, SourceProbeSummary, default_title_from_text,
    normalize_epoch_ms, open_sqlite_readonly, path_is_existing_dir, table_columns,
    table_exists, truncate_message_text, user_home_dir,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub fn default_root() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("opencode"));
    }
    if cfg!(windows) {
        if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(local_app_data).join("opencode"));
        }
    }
    user_home_dir().map(|home| home.join(".local").join("share").join("opencode"))
}

fn resolve_db_path(root: &Path) -> PathBuf {
    if root.is_file() {
        root.to_path_buf()
    } else {
        root.join("opencode.db")
    }
}

fn is_probe_working_directory(path: Option<&str>) -> bool {
    path.is_some_and(|value| {
        Path::new(value).components().any(|component| {
            component
                .as_os_str()
                .to_string_lossy()
                .eq_ignore_ascii_case("ocwd")
        })
    })
}

pub fn quick_probe(
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> SourceProbeSummary {
    let discovery = discover(excluded_external_ids);
    discovery.summary
}

pub fn discover(
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> ProviderDiscoveryResult {
    let root = default_root();
    let Some(root_path) = root else {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(ImportSourceKind::OpenCode, None),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    };

    let db_path = resolve_db_path(&root_path);
    if !db_path.is_file() {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(ImportSourceKind::OpenCode, Some(root_path)),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    }

    let conn = match open_sqlite_readonly(&db_path) {
        Ok(c) => c,
        Err(err) => {
            return ProviderDiscoveryResult {
                summary: SourceProbeSummary::with_error(
                    ImportSourceKind::OpenCode,
                    Some(root_path),
                    err,
                ),
                workspaces: Vec::new(),
                sessions: Vec::new(),
            };
        }
    };

    let workspaces = match load_projects(&conn) {
        Ok(ws) => ws,
        Err(err) => {
            return ProviderDiscoveryResult {
                summary: SourceProbeSummary::with_error(
                    ImportSourceKind::OpenCode,
                    Some(root_path),
                    err,
                ),
                workspaces: Vec::new(),
                sessions: Vec::new(),
            };
        }
    };

    let ws_by_id: HashMap<String, &DiscoveredExternalWorkspace> = workspaces
        .iter()
        .map(|w| (w.external_workspace_id.clone(), w))
        .collect();

    let raw_sessions = match load_raw_sessions(&conn) {
        Ok(rows) => rows,
        Err(err) => {
            return ProviderDiscoveryResult {
                summary: SourceProbeSummary::with_error(
                    ImportSourceKind::OpenCode,
                    Some(root_path),
                    err,
                ),
                workspaces: Vec::new(),
                sessions: Vec::new(),
            };
        }
    };

    let mut sessions = Vec::new();
    let mut active_ws_ids = HashSet::new();

    for row in raw_sessions {
        if excluded_external_ids.contains(&(ImportSourceKind::OpenCode, row.id.clone())) {
            continue;
        }
        let turns = match load_session_turns(&conn, &row.id) {
            Ok(t) if !t.is_empty() => t,
            _ => continue,
        };

        let ws_hint = row
            .project_id
            .as_ref()
            .and_then(|pid| ws_by_id.get(pid).copied());

        let cwd = row
            .directory
            .clone()
            .filter(|d| !d.trim().is_empty())
            .or_else(|| ws_hint.and_then(|w| w.path.clone()));
        if is_probe_working_directory(cwd.as_deref()) {
            continue;
        }
        let ws_is_default = ws_hint.is_some_and(|w| w.is_default_bucket);
        if !ws_is_default && cwd.is_some() && !path_is_existing_dir(cwd.as_deref()) {
            continue;
        }

        let first_user = turns
            .iter()
            .find(|t| !t.user_text.is_empty())
            .map(|t| t.user_text.as_str())
            .unwrap_or("");
        let title = row
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| default_title_from_text(first_user, "OpenCode Session"));


        if !ws_is_default && let Some(pid) = &row.project_id {
            active_ws_ids.insert(pid.clone());
        }

        sessions.push(DiscoveredExternalSession {
            provider: ImportSourceKind::OpenCode,
            external_session_id: row.id,
            external_workspace_id: row.project_id,
            workspace_name_hint: ws_hint.map(|w| w.name.clone()),
            workspace_path_hint: ws_hint.and_then(|w| w.path.clone()),
            title,
            turn_count: turns.len(),
            created_at_ms: normalize_epoch_ms(row.time_created),
            updated_at_ms: normalize_epoch_ms(row.time_updated),
            cwd,
        });
    }

    let summary = SourceProbeSummary {
        provider: ImportSourceKind::OpenCode,
        available: true,
        root_path: Some(root_path),
        workspace_count: active_ws_ids.len(),
        session_count: sessions.len(),
        error: None,
    };

    ProviderDiscoveryResult {
        summary,
        workspaces,
        sessions,
    }
}

pub fn load_transcript(
    external_session_id: &str,
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> Result<ImportedTranscript, String> {
    if excluded_external_ids.contains(&(ImportSourceKind::OpenCode, external_session_id.to_owned()))
    {
        return Err(format!(
            "opencode session {external_session_id} is managed by Tron"
        ));
    }
    let root = default_root()
        .ok_or_else(|| "cannot resolve OpenCode data directory".to_owned())?;
    let db_path = resolve_db_path(&root);
    if !db_path.is_file() {
        return Err(format!(
            "opencode database not found at {}",
            db_path.display()
        ));
    }

    let conn = open_sqlite_readonly(&db_path)?;
    let row = load_single_raw_session(&conn, external_session_id)?.ok_or_else(|| {
        format!("opencode session not found or archived/child: {external_session_id}")
    })?;
    let project_path = row.project_id.as_deref().and_then(|project_id| {
        load_projects(&conn)
            .ok()?
            .into_iter()
            .find(|project| project.external_workspace_id == project_id)
            .and_then(|project| project.path)
    });
    let cwd = row
        .directory
        .as_deref()
        .filter(|directory| !directory.trim().is_empty())
        .or(project_path.as_deref());
    if is_probe_working_directory(cwd) {
        return Err("opencode probe session is not importable".to_owned());
    }

    let turns = load_session_turns(&conn, &row.id)?;
    if turns.is_empty() {
        return Err(format!(
            "opencode session {external_session_id} has no plain-text dialogue"
        ));
    }

    let first_user = turns
        .iter()
        .find(|t| !t.user_text.is_empty())
        .map(|t| t.user_text.as_str())
        .unwrap_or("");
    let title = row
        .title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| default_title_from_text(first_user, "OpenCode Session"));

    Ok(ImportedTranscript {
        provider: ImportSourceKind::OpenCode,
        external_session_id: row.id,
        external_workspace_id: row.project_id,
        title,
        original_cwd: row.directory.filter(|d| !d.trim().is_empty()),
        created_at_ms: normalize_epoch_ms(row.time_created),
        updated_at_ms: normalize_epoch_ms(row.time_updated),
        turns,
        supports_external_binding: true,
    })
}

struct RawSessionRow {
    id: String,
    project_id: Option<String>,
    directory: Option<String>,
    title: Option<String>,
    time_created: i64,
    time_updated: i64,
}

fn load_projects(conn: &Connection) -> Result<Vec<DiscoveredExternalWorkspace>, String> {
    if !table_exists(conn, "project") {
        return Ok(Vec::new());
    }
    let cols = table_columns(conn, "project");
    let archived_filter = if cols.contains("time_archived") {
        "WHERE time_archived IS NULL"
    } else {
        ""
    };
    let name_expr = if cols.contains("name") {
        "name"
    } else {
        "NULL"
    };
    let sql = format!("SELECT id, worktree, {name_expr} FROM project {archived_filter}");

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("failed to query opencode project: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|e| format!("failed to iterate opencode project: {e}"))?;

    let mut out = Vec::new();
    for item in rows.flatten() {
        let (id, worktree, name) = item;
        let is_default = id == "global" || worktree.trim() == "/";
        let resolved_name = if is_default {
            "Defaults".to_owned()
        } else {
            name.as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    Path::new(&worktree)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .filter(|n| !n.is_empty())
                })
                .unwrap_or_else(|| worktree.clone())
        };
        out.push(DiscoveredExternalWorkspace {
            provider: ImportSourceKind::OpenCode,
            external_workspace_id: id,
            name: resolved_name,
            path: if is_default { None } else { Some(worktree) },
            is_default_bucket: is_default,
        });
    }
    Ok(out)
}

fn build_session_query(conn: &Connection, single_id_clause: bool) -> Option<String> {
    let table = if table_exists(conn, "session_v2") {
        "session_v2"
    } else if table_exists(conn, "session") {
        "session"
    } else {
        return None;
    };

    let cols = table_columns(conn, table);
    let mut filters = Vec::new();
    if cols.contains("time_archived") {
        filters.push("time_archived IS NULL");
    }
    if cols.contains("time_deleted") {
        filters.push("time_deleted IS NULL");
    }
    if cols.contains("parent_id") {
        filters.push("parent_id IS NULL");
    }
    if cols.contains("fork_session_id") {
        filters.push("fork_session_id IS NULL");
    }
    if single_id_clause {
        filters.push("id = ?1");
    }

    let where_clause = if filters.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", filters.join(" AND "))
    };

    let dir_expr = if cols.contains("directory") {
        "directory"
    } else {
        "NULL"
    };
    let proj_expr = if cols.contains("project_id") {
        "project_id"
    } else {
        "NULL"
    };
    let title_expr = if cols.contains("title") {
        "title"
    } else {
        "NULL"
    };

    Some(format!(
        "SELECT id, {proj_expr}, {dir_expr}, {title_expr}, time_created, time_updated FROM {table} {where_clause} ORDER BY time_updated DESC"
    ))
}

fn load_raw_sessions(conn: &Connection) -> Result<Vec<RawSessionRow>, String> {
    let Some(sql) = build_session_query(conn, false) else {
        return Ok(Vec::new());
    };
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("failed to query opencode sessions: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(RawSessionRow {
                id: row.get(0)?,
                project_id: row.get(1)?,
                directory: row.get(2)?,
                title: row.get(3)?,
                time_created: row.get(4)?,
                time_updated: row.get(5)?,
            })
        })
        .map_err(|e| format!("failed to read opencode sessions: {e}"))?;
    Ok(rows.flatten().collect())
}

fn load_single_raw_session(
    conn: &Connection,
    session_id: &str,
) -> Result<Option<RawSessionRow>, String> {
    let Some(sql) = build_session_query(conn, true) else {
        return Ok(None);
    };
    conn.query_row(&sql, [session_id], |row| {
        Ok(RawSessionRow {
            id: row.get(0)?,
            project_id: row.get(1)?,
            directory: row.get(2)?,
            title: row.get(3)?,
            time_created: row.get(4)?,
            time_updated: row.get(5)?,
        })
    })
    .optional()
    .map_err(|e| format!("failed to query opencode session {session_id}: {e}"))
}

fn load_session_turns(conn: &Connection, session_id: &str) -> Result<Vec<ImportedTurn>, String> {
    let messages = if table_exists(conn, "session_message") {
        load_v2_messages(conn, session_id)?
    } else if table_exists(conn, "message") {
        load_legacy_messages(conn, session_id)?
    } else {
        Vec::new()
    };

    Ok(build_turns_from_messages(messages))
}

struct RawMsg {
    role: String,
    text: String,
    created_ms: i64,
    updated_ms: i64,
}

fn load_v2_messages(conn: &Connection, session_id: &str) -> Result<Vec<RawMsg>, String> {
    let has_parts = table_exists(conn, "session_part");
    let mut stmt = conn
        .prepare(
            "SELECT id, type, data, time_created, time_updated
             FROM session_message
             WHERE session_id = ?1 AND type IN ('user', 'assistant')
             ORDER BY seq ASC, time_created ASC, id ASC",
        )
        .map_err(|e| format!("failed to query session_message: {e}"))?;

    let rows = stmt
        .query_map([session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(|e| format!("failed to read session_message: {e}"))?;

    let mut out = Vec::new();
    for item in rows.flatten() {
        let (msg_id, msg_type, data_json, created, updated) = item;
        let mut text = extract_v2_message_text(&msg_type, &data_json);
        if text.is_empty() && has_parts {
            text = load_parts_text(conn, "session_part", &msg_id);
        }
        if !text.trim().is_empty() {
            out.push(RawMsg {
                role: msg_type,
                text,
                created_ms: normalize_epoch_ms(created),
                updated_ms: normalize_epoch_ms(updated),
            });
        }
    }
    Ok(out)
}

fn load_legacy_messages(conn: &Connection, session_id: &str) -> Result<Vec<RawMsg>, String> {
    let has_parts = table_exists(conn, "part");
    let mut stmt = conn
        .prepare(
            "SELECT id, data, time_created, time_updated
             FROM message
             WHERE session_id = ?1
             ORDER BY time_created ASC, id ASC",
        )
        .map_err(|e| format!("failed to query legacy message: {e}"))?;

    let rows = stmt
        .query_map([session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| format!("failed to read legacy message: {e}"))?;

    let mut out = Vec::new();
    for item in rows.flatten() {
        let (msg_id, data_json, created, updated) = item;
        let Ok(val) = serde_json::from_str::<Value>(&data_json) else {
            continue;
        };
        let role = val
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if role != "user" && role != "assistant" {
            continue;
        }
        let mut text = extract_v2_message_text(&role, &data_json);
        if text.is_empty() && has_parts {
            text = load_parts_text(conn, "part", &msg_id);
        }
        if !text.trim().is_empty() {
            out.push(RawMsg {
                role,
                text,
                created_ms: normalize_epoch_ms(created),
                updated_ms: normalize_epoch_ms(updated),
            });
        }
    }
    Ok(out)
}

fn load_parts_text(conn: &Connection, table: &str, message_id: &str) -> String {
    let cols = table_columns(conn, table);
    let order_col = if cols.contains("ordinal") {
        "ordinal ASC"
    } else {
        "time_created ASC"
    };
    let sql = format!(
        "SELECT data FROM {table} WHERE message_id = ?1 AND type = 'text' ORDER BY {order_col}"
    );
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return String::new();
    };
    let Ok(rows) = stmt.query_map([message_id], |row| row.get::<_, String>(0)) else {
        return String::new();
    };

    let mut parts = Vec::new();
    for data_str in rows.flatten() {
        if let Ok(val) = serde_json::from_str::<Value>(&data_str)
            && let Some(text) = val.get("text").and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            parts.push(text.trim().to_owned());
        }
    }
    parts.join("\n\n")
}

fn extract_v2_message_text(msg_type: &str, data_json: &str) -> String {
    let Ok(val) = serde_json::from_str::<Value>(data_json) else {
        return String::new();
    };

    if msg_type == "user" {
        if let Some(text) = val.get("text").and_then(Value::as_str)
            && !text.trim().is_empty()
        {
            return text.trim().to_owned();
        }
    }

    if let Some(content) = val.get("content") {
        if let Some(s) = content.as_str()
            && !s.trim().is_empty()
        {
            return s.trim().to_owned();
        }
        if let Some(arr) = content.as_array() {
            let mut segments = Vec::new();
            for item in arr {
                if let Some(s) = item.as_str() {
                    if !s.trim().is_empty() {
                        segments.push(s.trim().to_owned());
                    }
                    continue;
                }
                let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                if matches!(kind, "text" | "output_text" | "input_text")
                    && let Some(t) = item.get("text").and_then(Value::as_str)
                    && !t.trim().is_empty()
                {
                    segments.push(t.trim().to_owned());
                }
            }
            if !segments.is_empty() {
                return segments.join("\n\n");
            }
        }
    }

    if let Some(text) = val.get("text").and_then(Value::as_str)
        && !text.trim().is_empty()
    {
        return text.trim().to_owned();
    }

    String::new()
}

fn build_turns_from_messages(messages: Vec<RawMsg>) -> Vec<ImportedTurn> {
    let mut turns: Vec<ImportedTurn> = Vec::new();
    let mut current_user: Option<String> = None;
    let mut current_assistant: Vec<String> = Vec::new();
    let mut started_ms: i64 = 0;
    let mut finished_ms: i64 = 0;

    let flush = |turns: &mut Vec<ImportedTurn>,
                 user: &mut Option<String>,
                 assistant: &mut Vec<String>,
                 start: i64,
                 finish: i64| {
        let user_text = user
            .take()
            .map(|u| truncate_message_text(&u))
            .unwrap_or_default();
        let assistant_joined = assistant.join("\n\n");
        assistant.clear();
        let assistant_text = truncate_message_text(&assistant_joined);
        if !user_text.is_empty() || !assistant_text.is_empty() {
            turns.push(ImportedTurn {
                started_at_ms: start,
                finished_at_ms: finish.max(start),
                user_text,
                assistant_text,
            });
        }
    };

    for msg in messages {
        if msg.role == "user" {
            if current_user.is_some() || !current_assistant.is_empty() {
                flush(
                    &mut turns,
                    &mut current_user,
                    &mut current_assistant,
                    started_ms,
                    finished_ms,
                );
            }
            started_ms = msg.created_ms;
            finished_ms = msg.updated_ms;
            current_user = Some(msg.text);
        } else if msg.role == "assistant" {
            if started_ms == 0 {
                started_ms = msg.created_ms;
            }
            finished_ms = msg.updated_ms.max(finished_ms);
            current_assistant.push(msg.text);
        }
    }

    if current_user.is_some() || !current_assistant.is_empty() {
        flush(
            &mut turns,
            &mut current_user,
            &mut current_assistant,
            started_ms,
            finished_ms,
        );
    }

    turns
}
