use super::types::{
    DiscoveredExternalSession, DiscoveredExternalWorkspace, ImportSourceKind, ImportedTranscript,
    ImportedTurn, ProviderDiscoveryResult, SourceProbeSummary, default_title_from_text,
    normalize_epoch_ms, open_sqlite_readonly, parse_iso_timestamp_ms,
    path_is_existing_dir, table_columns, table_exists, truncate_message_text, user_home_dir,
};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};

pub fn default_root() -> Option<PathBuf> {
    if let Some(codex_home) = std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(codex_home));
    }
    user_home_dir().map(|home| home.join(".codex"))
}

fn find_latest_state_sqlite(root: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if let Some(rest) = name.strip_prefix("state_")
            && let Some(num_str) = rest.strip_suffix(".sqlite")
            && let Ok(num) = num_str.parse::<u64>()
        {
            if best.as_ref().map(|(n, _)| num > *n).unwrap_or(true) {
                best = Some((num, path));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn is_in_archived_sessions(root: &Path, rollout_path: &Path) -> bool {
    let archived_dir = root.join("archived_sessions");
    rollout_path.starts_with(&archived_dir)
        || rollout_path
            .components()
            .any(|c| c.as_os_str() == "archived_sessions")
}

pub fn quick_probe(
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> SourceProbeSummary {
    let root = default_root();
    let Some(root_path) = root else {
        return SourceProbeSummary::unavailable(ImportSourceKind::Codex, None);
    };
    if !root_path.is_dir() {
        return SourceProbeSummary::unavailable(ImportSourceKind::Codex, Some(root_path));
    }

    if let Some(db_path) = find_latest_state_sqlite(&root_path) {
        let conn = match open_sqlite_readonly(&db_path) {
            Ok(c) => c,
            Err(err) => {
                return SourceProbeSummary::with_error(
                    ImportSourceKind::Codex,
                    Some(root_path),
                    err,
                );
            }
        };
        let rows = match load_threads_from_sqlite(&conn) {
            Ok(r) => r,
            Err(err) => {
                return SourceProbeSummary::with_error(
                    ImportSourceKind::Codex,
                    Some(root_path),
                    err,
                );
            }
        };

        let mut ws_keys = HashSet::new();
        let mut session_count = 0usize;
        for row in rows {
            if excluded_external_ids.contains(&(ImportSourceKind::Codex, row.id.clone())) {
                continue;
            }
            if is_subagent_source(row.source.as_deref()) {
                continue;
            }
            let rollout = Path::new(&row.rollout_path);
            if !rollout.is_file() || is_in_archived_sessions(&root_path, rollout) {
                continue;
            }
            if !parse_rollout_file(rollout, true)
                .is_ok_and(|rollout| !rollout.is_subagent && !rollout.turns.is_empty())
            {
                continue;
            }
            session_count += 1;
            let ws_key = row
                .project_id
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| row.cwd.clone());
            ws_keys.insert(ws_key);
        }

        return SourceProbeSummary {
            provider: ImportSourceKind::Codex,
            available: true,
            root_path: Some(root_path),
            workspace_count: ws_keys.len(),
            session_count,
            error: None,
        };
    }

    // Fallback when no state_*.sqlite exists
    discover(excluded_external_ids).summary
}

pub fn discover(
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> ProviderDiscoveryResult {
    let root = default_root();
    let Some(root_path) = root else {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(ImportSourceKind::Codex, None),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    };
    if !root_path.is_dir() {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(ImportSourceKind::Codex, Some(root_path)),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    }

    if let Some(db_path) = find_latest_state_sqlite(&root_path) {
        return discover_from_sqlite(&root_path, &db_path, excluded_external_ids);
    }

    discover_from_jsonl_fallback(&root_path, excluded_external_ids)
}

fn discover_from_sqlite(
    root_path: &Path,
    db_path: &Path,
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> ProviderDiscoveryResult {
    let conn = match open_sqlite_readonly(db_path) {
        Ok(c) => c,
        Err(err) => {
            return ProviderDiscoveryResult {
                summary: SourceProbeSummary::with_error(
                    ImportSourceKind::Codex,
                    Some(root_path.to_path_buf()),
                    err,
                ),
                workspaces: Vec::new(),
                sessions: Vec::new(),
            };
        }
    };

    let workspaces = load_projects_from_sqlite(&conn).unwrap_or_default();
    let ws_by_id: HashMap<String, &DiscoveredExternalWorkspace> = workspaces
        .iter()
        .map(|w| (w.external_workspace_id.clone(), w))
        .collect();

    let rows = match load_threads_from_sqlite(&conn) {
        Ok(r) => r,
        Err(err) => {
            return ProviderDiscoveryResult {
                summary: SourceProbeSummary::with_error(
                    ImportSourceKind::Codex,
                    Some(root_path.to_path_buf()),
                    err,
                ),
                workspaces: Vec::new(),
                sessions: Vec::new(),
            };
        }
    };

    let mut sessions = Vec::new();
    let mut ws_keys = HashSet::new();

    for row in rows {
        if excluded_external_ids.contains(&(ImportSourceKind::Codex, row.id.clone())) {
            continue;
        }
        if is_subagent_source(row.source.as_deref()) {
            continue;
        }
        let rollout = Path::new(&row.rollout_path);
        if !rollout.is_file() || is_in_archived_sessions(root_path, rollout) {
            continue;
        }
        let Ok(parsed) = parse_rollout_file(rollout, false) else {
            continue;
        };
        if parsed.is_subagent || parsed.turns.is_empty() {
            continue;
        }

        let ws_hint = row
            .project_id
            .as_ref()
            .and_then(|pid| ws_by_id.get(pid).copied());

        let cwd = if !row.cwd.trim().is_empty() {
            Some(row.cwd.clone())
        } else {
            parsed.cwd.clone()
        };
        if cwd.is_some() && !path_is_existing_dir(cwd.as_deref()) {
            continue;
        }

        let first_user = parsed
            .turns
            .iter()
            .find(|t| !t.user_text.is_empty())
            .map(|t| t.user_text.as_str())
            .unwrap_or("");
        let title = if !row.title.trim().is_empty() {
            row.title.trim().to_owned()
        } else if !row.first_user_message.trim().is_empty() {
            default_title_from_text(&row.first_user_message, "Codex Session")
        } else {
            default_title_from_text(first_user, "Codex Session")
        };

        let ws_key = row
            .project_id
            .clone()
            .filter(|p| !p.is_empty())
            .or_else(|| cwd.clone())
            .unwrap_or_default();
        if !ws_key.is_empty() {
            ws_keys.insert(ws_key);
        }

        sessions.push(DiscoveredExternalSession {
            provider: ImportSourceKind::Codex,
            external_session_id: row.id,
            external_workspace_id: row.project_id,
            workspace_name_hint: ws_hint.map(|w| w.name.clone()),
            workspace_path_hint: ws_hint.and_then(|w| w.path.clone()),
            title,
            turn_count: parsed.turns.len(),
            created_at_ms: normalize_epoch_ms(row.created_at_ms),
            updated_at_ms: normalize_epoch_ms(row.updated_at_ms),
            cwd,
        });
    }

    ProviderDiscoveryResult {
        summary: SourceProbeSummary {
            provider: ImportSourceKind::Codex,
            available: true,
            root_path: Some(root_path.to_path_buf()),
            workspace_count: ws_keys.len(),
            session_count: sessions.len(),
            error: None,
        },
        workspaces,
        sessions,
    }
}

fn discover_from_jsonl_fallback(
    root_path: &Path,
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> ProviderDiscoveryResult {
    let sessions_dir = root_path.join("sessions");
    if !sessions_dir.is_dir() {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(
                ImportSourceKind::Codex,
                Some(root_path.to_path_buf()),
            ),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    }

    let mut files = Vec::new();
    collect_jsonl_files(&sessions_dir, &mut files);

    let mut sessions = Vec::new();
    let mut ws_keys = HashSet::new();

    for path in files {
        let Ok(parsed) = parse_rollout_file(&path, false) else {
            continue;
        };
        if parsed.is_subagent || parsed.turns.is_empty() {
            continue;
        }
        let Some(session_id) = parsed.session_id else {
            continue;
        };
        if excluded_external_ids.contains(&(ImportSourceKind::Codex, session_id.clone())) {
            continue;
        }

        let cwd = parsed.cwd.filter(|c| !c.trim().is_empty());
        if cwd.is_some() && !path_is_existing_dir(cwd.as_deref()) {
            continue;
        }
        let first_user = parsed
            .turns
            .iter()
            .find(|t| !t.user_text.is_empty())
            .map(|t| t.user_text.as_str())
            .unwrap_or("");
        let title = default_title_from_text(first_user, "Codex Session");
        let created_at_ms = parsed
            .created_at_ms
            .or_else(|| parsed.turns.first().map(|t| t.started_at_ms))
            .unwrap_or(0);
        let updated_at_ms = parsed
            .turns
            .last()
            .map(|t| t.finished_at_ms)
            .unwrap_or(created_at_ms);

        if let Some(ref c) = cwd {
            ws_keys.insert(c.clone());
        }

        sessions.push(DiscoveredExternalSession {
            provider: ImportSourceKind::Codex,
            external_session_id: session_id,
            external_workspace_id: None,
            workspace_name_hint: None,
            workspace_path_hint: cwd.clone(),
            title,
            turn_count: parsed.turns.len(),
            created_at_ms,
            updated_at_ms,
            cwd,
        });
    }

    ProviderDiscoveryResult {
        summary: SourceProbeSummary {
            provider: ImportSourceKind::Codex,
            available: true,
            root_path: Some(root_path.to_path_buf()),
            workspace_count: ws_keys.len(),
            session_count: sessions.len(),
            error: None,
        },
        workspaces: Vec::new(),
        sessions,
    }
}

pub fn load_transcript(
    external_session_id: &str,
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> Result<ImportedTranscript, String> {
    if excluded_external_ids.contains(&(ImportSourceKind::Codex, external_session_id.to_owned())) {
        return Err(format!(
            "codex session {external_session_id} is managed by Tron"
        ));
    }
    let root = default_root()
        .ok_or_else(|| "cannot resolve Codex home directory".to_owned())?;

    if let Some(db_path) = find_latest_state_sqlite(&root) {
        let conn = open_sqlite_readonly(&db_path)?;
        if let Some(row) = load_single_thread_from_sqlite(&conn, external_session_id)? {
            if is_subagent_source(row.source.as_deref()) {
                return Err(format!(
                    "codex session {external_session_id} is a subagent session"
                ));
            }
            let rollout = Path::new(&row.rollout_path);
            if !rollout.is_file() || is_in_archived_sessions(&root, rollout) {
                return Err(format!(
                    "codex rollout file missing or archived: {}",
                    row.rollout_path
                ));
            }
            let parsed = parse_rollout_file(rollout, false)?;
            if parsed.is_subagent || parsed.turns.is_empty() {
                return Err(format!(
                    "codex session {external_session_id} has no plain-text dialogue"
                ));
            }
            let first_user = parsed
                .turns
                .iter()
                .find(|t| !t.user_text.is_empty())
                .map(|t| t.user_text.as_str())
                .unwrap_or("");
            let title = if !row.title.trim().is_empty() {
                row.title.trim().to_owned()
            } else {
                default_title_from_text(first_user, "Codex Session")
            };
            let cwd = if !row.cwd.trim().is_empty() {
                Some(row.cwd)
            } else {
                parsed.cwd
            };
            return Ok(ImportedTranscript {
                provider: ImportSourceKind::Codex,
                external_session_id: row.id,
                external_workspace_id: row.project_id,
                title,
                original_cwd: cwd,
                created_at_ms: normalize_epoch_ms(row.created_at_ms),
                updated_at_ms: normalize_epoch_ms(row.updated_at_ms),
                turns: parsed.turns,
                supports_external_binding: true,
            });
        }
    }

    // Fallback: search sessions/**/*.jsonl
    let sessions_dir = root.join("sessions");
    if sessions_dir.is_dir() {
        let mut files = Vec::new();
        collect_jsonl_files(&sessions_dir, &mut files);
        for path in files {
            let Ok(parsed) = parse_rollout_file(&path, false) else {
                continue;
            };
            if parsed.session_id.as_deref() == Some(external_session_id) {
                if parsed.is_subagent || parsed.turns.is_empty() {
                    return Err(format!(
                        "codex session {external_session_id} is subagent or empty"
                    ));
                }
                let first_user = parsed
                    .turns
                    .iter()
                    .find(|t| !t.user_text.is_empty())
                    .map(|t| t.user_text.as_str())
                    .unwrap_or("");
                let created_at_ms = parsed
                    .created_at_ms
                    .or_else(|| parsed.turns.first().map(|t| t.started_at_ms))
                    .unwrap_or(0);
                let updated_at_ms = parsed
                    .turns
                    .last()
                    .map(|t| t.finished_at_ms)
                    .unwrap_or(created_at_ms);
                return Ok(ImportedTranscript {
                    provider: ImportSourceKind::Codex,
                    external_session_id: external_session_id.to_owned(),
                    external_workspace_id: None,
                    title: default_title_from_text(first_user, "Codex Session"),
                    original_cwd: parsed.cwd,
                    created_at_ms,
                    updated_at_ms,
                    turns: parsed.turns,
                    supports_external_binding: true,
                });
            }
        }
    }

    Err(format!("codex session not found: {external_session_id}"))
}

fn collect_jsonl_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if !matches!(
                entry.file_name().to_str(),
                Some("archived_sessions" | "deleted" | "trash")
            ) {
                collect_jsonl_files(&path, out);
            }
        } else if kind.is_file()
            && (path.extension().and_then(|ext| ext.to_str()) == Some("jsonl")
                || path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.ends_with(".jsonl.zstd") || name.ends_with(".jsonl.zst")
                    }))
        {
            out.push(path);
        }
    }
}

struct ThreadRow {
    id: String,
    rollout_path: String,
    cwd: String,
    title: String,
    source: Option<String>,
    created_at_ms: i64,
    updated_at_ms: i64,
    first_user_message: String,
    project_id: Option<String>,
}

fn load_projects_from_sqlite(
    conn: &Connection,
) -> Result<Vec<DiscoveredExternalWorkspace>, String> {
    if !table_exists(conn, "projects") {
        return Ok(Vec::new());
    }
    let has_roots = table_exists(conn, "project_roots");
    let mut roots_map: HashMap<String, String> = HashMap::new();
    if has_roots {
        if let Ok(mut stmt) =
            conn.prepare("SELECT project_id, path FROM project_roots ORDER BY position ASC")
            && let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
        {
            for (pid, path) in rows.flatten() {
                roots_map.entry(pid).or_insert(path);
            }
        }
    }

    let mut stmt = conn
        .prepare("SELECT id, name FROM projects ORDER BY position ASC")
        .map_err(|e| format!("failed to query codex projects: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("failed to read codex projects: {e}"))?;

    let mut out = Vec::new();
    for (id, name) in rows.flatten() {
        let path = roots_map.get(&id).cloned();
        out.push(DiscoveredExternalWorkspace {
            provider: ImportSourceKind::Codex,
            external_workspace_id: id,
            name,
            path,
            is_default_bucket: false,
        });
    }
    Ok(out)
}

fn build_threads_query(conn: &Connection, single_id: bool) -> Result<String, String> {
    if !table_exists(conn, "threads") {
        return Err("codex state database missing threads table".to_owned());
    }
    let cols = table_columns(conn, "threads");
    let has_spawn_edges = table_exists(conn, "thread_spawn_edges");

    let mut filters = Vec::new();
    if cols.contains("archived") {
        filters.push("archived = 0");
    }
    if cols.contains("archived_at") {
        filters.push("archived_at IS NULL");
    }
    if has_spawn_edges {
        filters.push("NOT EXISTS (SELECT 1 FROM thread_spawn_edges edges WHERE edges.child_thread_id=threads.id)");
    }
    if cols.contains("deleted_at") {
        filters.push("deleted_at IS NULL");
    }
    if cols.contains("forked_from_id") {
        filters.push("forked_from_id IS NULL");
    }
    if cols.contains("attached_thread_parent_id") {
        filters.push("attached_thread_parent_id IS NULL");
    }
    if single_id {
        filters.push("id = ?1");
    }

    let where_clause = if filters.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", filters.join(" AND "))
    };

    let created_expr = if cols.contains("created_at_ms") {
        "COALESCE(created_at_ms, created_at * 1000)"
    } else {
        "created_at * 1000"
    };
    let updated_expr = if cols.contains("updated_at_ms") {
        "COALESCE(updated_at_ms, updated_at * 1000)"
    } else {
        "updated_at * 1000"
    };
    let source_expr = if cols.contains("source") {
        "source"
    } else {
        "NULL"
    };
    let first_msg_expr = if cols.contains("first_user_message") {
        "first_user_message"
    } else {
        "''"
    };
    let project_expr = if cols.contains("project_id") {
        "project_id"
    } else {
        "NULL"
    };
    Ok(format!(
        "SELECT id, rollout_path, cwd, title, {source_expr}, {created_expr}, {updated_expr}, {first_msg_expr}, {project_expr}
         FROM threads {where_clause} ORDER BY {updated_expr} DESC"
    ))
}

fn load_threads_from_sqlite(conn: &Connection) -> Result<Vec<ThreadRow>, String> {
    if !table_exists(conn, "threads") {
        return Ok(Vec::new());
    }
    let sql = build_threads_query(conn, false)?;
    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| format!("failed to query codex threads: {e}"))?;
    let rows = stmt
        .query_map([], |row| {
            Ok(ThreadRow {
                id: row.get(0)?,
                rollout_path: row.get(1)?,
                cwd: row.get(2)?,
                title: row.get(3)?,
                source: row.get(4)?,
                created_at_ms: row.get(5)?,
                updated_at_ms: row.get(6)?,
                first_user_message: row.get(7)?,
                project_id: row.get(8)?,
            })
        })
        .map_err(|e| format!("failed to read codex threads: {e}"))?;
    Ok(rows.flatten().collect())
}

fn load_single_thread_from_sqlite(
    conn: &Connection,
    thread_id: &str,
) -> Result<Option<ThreadRow>, String> {
    if !table_exists(conn, "threads") {
        return Ok(None);
    }
    let sql = build_threads_query(conn, true)?;
    conn.query_row(&sql, [thread_id], |row| {
        Ok(ThreadRow {
            id: row.get(0)?,
            rollout_path: row.get(1)?,
            cwd: row.get(2)?,
            title: row.get(3)?,
            source: row.get(4)?,
            created_at_ms: row.get(5)?,
            updated_at_ms: row.get(6)?,
            first_user_message: row.get(7)?,
            project_id: row.get(8)?,
        })
    })
    .optional()
    .map_err(|e| format!("failed to query codex thread {thread_id}: {e}"))
}

fn is_subagent_source(source: Option<&str>) -> bool {
    let Some(s) = source.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let lower = s.to_ascii_lowercase();
    lower.contains("subagent") || lower.contains("thread_spawn")
}

struct ParsedRollout {
    session_id: Option<String>,
    cwd: Option<String>,
    created_at_ms: Option<i64>,
    is_subagent: bool,
    turns: Vec<ImportedTurn>,
}

fn parse_rollout_file(path: &Path, probe: bool) -> Result<ParsedRollout, String> {
    let file =
        File::open(path).map_err(|e| format!("failed to open rollout {}: {e}", path.display()))?;
    let mut reader: Box<dyn std::io::BufRead> = if matches!(
        path.extension().and_then(|extension| extension.to_str()),
        Some("zst" | "zstd")
    ) {
        let decoder = zstd::stream::read::Decoder::new(file)
            .map_err(|error| format!("failed to open compressed rollout: {error}"))?;
        Box::new(BufReader::new(decoder))
    } else {
        Box::new(BufReader::new(file))
    };

    let mut session_id: Option<String> = None;
    let mut cwd: Option<String> = None;
    let mut created_at_ms: Option<i64> = None;
    let mut is_subagent = false;

    let mut turns: Vec<ImportedTurn> = Vec::new();
    let mut cur_user: Vec<String> = Vec::new();
    let mut cur_assistant: Vec<String> = Vec::new();
    let mut cur_start_ms: i64 = 0;
    let mut cur_finish_ms: i64 = 0;

    let flush_turn = |turns: &mut Vec<ImportedTurn>,
                      user: &mut Vec<String>,
                      assistant: &mut Vec<String>,
                      start: i64,
                      finish: i64| {
        let user_text = truncate_message_text(&user.join("\n\n"));
        let assistant_text = truncate_message_text(&assistant.join("\n\n"));
        user.clear();
        assistant.clear();
        if !user_text.is_empty() || !assistant_text.is_empty() {
            turns.push(ImportedTurn {
                started_at_ms: start,
                finished_at_ms: finish.max(start),
                user_text,
                assistant_text,
            });
        }
    };

    let mut line = Vec::new();
    loop {
        let read = super::types::read_jsonl_line(&mut reader, &mut line)
            .map_err(|error| format!("failed to read session JSONL: {error}"))?;
        if !read {
            break;
        }
        let Ok(val) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };

        let line_ts = val
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(parse_iso_timestamp_ms)
            .unwrap_or(0);
        let item_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        let payload = val.get("payload");

        match item_type {
            "session_meta" => {
                if let Some(pl) = payload {
                    if session_id.is_none() {
                        session_id = pl
                            .get("id")
                            .or_else(|| pl.get("session_id"))
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                    }
                    if cwd.is_none() {
                        cwd = pl.get("cwd").and_then(Value::as_str).map(str::to_owned);
                    }
                    if created_at_ms.is_none() {
                        created_at_ms = pl
                            .get("timestamp")
                            .and_then(Value::as_str)
                            .and_then(parse_iso_timestamp_ms)
                            .or(if line_ts > 0 { Some(line_ts) } else { None });
                    }
                    if pl
                        .get("forked_from_id")
                        .is_some_and(|value| !value.is_null())
                    {
                        is_subagent = true;
                    }
                    if let Some(src) = pl.get("source") {
                        let src_str = src.to_string().to_ascii_lowercase();
                        if src_str.contains("subagent") || src_str.contains("thread_spawn") {
                            is_subagent = true;
                        }
                    }
                }
            }
            "turn_context" => {
                if !cur_user.is_empty() || !cur_assistant.is_empty() {
                    flush_turn(
                        &mut turns,
                        &mut cur_user,
                        &mut cur_assistant,
                        cur_start_ms,
                        cur_finish_ms,
                    );
                }
                cur_start_ms = line_ts;
                cur_finish_ms = line_ts;
            }
            "event_msg" => {
                if let Some(pl) = payload
                    && pl.get("type").and_then(Value::as_str) == Some("task_started")
                {
                    if !cur_user.is_empty() || !cur_assistant.is_empty() {
                        flush_turn(
                            &mut turns,
                            &mut cur_user,
                            &mut cur_assistant,
                            cur_start_ms,
                            cur_finish_ms,
                        );
                    }
                    cur_start_ms = line_ts;
                    cur_finish_ms = line_ts;
                }
            }
            "response_item" => {
                let Some(pl) = payload else { continue };
                if pl.get("type").and_then(Value::as_str) != Some("message") {
                    continue;
                }
                let role = pl.get("role").and_then(Value::as_str).unwrap_or("");
                if role != "user" && role != "assistant" {
                    continue;
                }
                let text = extract_codex_message_text(role, pl.get("content"));
                if text.is_empty() {
                    continue;
                }
                if role == "user" {
                    if !cur_assistant.is_empty() {
                        flush_turn(
                            &mut turns,
                            &mut cur_user,
                            &mut cur_assistant,
                            cur_start_ms,
                            cur_finish_ms,
                        );
                        cur_start_ms = line_ts;
                    } else if cur_start_ms == 0 {
                        cur_start_ms = line_ts;
                    }
                    cur_finish_ms = line_ts.max(cur_finish_ms);
                    cur_user.push(text);
                } else {
                    if cur_start_ms == 0 {
                        cur_start_ms = line_ts;
                    }
                    cur_finish_ms = line_ts.max(cur_finish_ms);
                    cur_assistant.push(text);
                }
                if probe {
                    break;
                }
            }
            _ => {}
        }
    }

    if !cur_user.is_empty() || !cur_assistant.is_empty() {
        flush_turn(
            &mut turns,
            &mut cur_user,
            &mut cur_assistant,
            cur_start_ms,
            cur_finish_ms,
        );
    }

    Ok(ParsedRollout {
        session_id,
        cwd,
        created_at_ms,
        is_subagent,
        turns,
    })
}

fn extract_codex_message_text(role: &str, content: Option<&Value>) -> String {
    let Some(content) = content else {
        return String::new();
    };
    if let Some(s) = content.as_str() {
        let trimmed = s.trim();
        if role == "user" && is_codex_wrapper_block(trimmed) {
            return String::new();
        }
        return trimmed.to_owned();
    }
    let Some(arr) = content.as_array() else {
        return String::new();
    };
    let mut parts = Vec::new();
    for item in arr {
        let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
        if !matches!(kind, "input_text" | "output_text" | "text") {
            continue;
        }
        let Some(text) = item.get("text").and_then(Value::as_str) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if role == "user" && is_codex_wrapper_block(trimmed) {
            continue;
        }
        parts.push(trimmed.to_owned());
    }
    parts.join("\n\n")
}

fn is_codex_wrapper_block(text: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "<environment_context>",
        "<user_instructions>",
        "<permissions instructions>",
        "<collaboration_mode>",
        "<system-reminder>",
        "<turn_aborted>",
        "<INSTRUCTIONS>",
        "# AGENTS.md instructions for ",
    ];
    PREFIXES.iter().any(|p| text.starts_with(p))
}
