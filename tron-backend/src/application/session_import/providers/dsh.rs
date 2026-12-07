use super::types::{
    DiscoveredExternalSession, DiscoveredExternalWorkspace, ImportSourceKind, ImportedTranscript,
    ImportedTurn, ProviderDiscoveryResult, SourceProbeSummary, default_title_from_text,
    path_is_existing_dir, truncate_message_text, user_home_dir,
};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

pub fn default_root() -> Option<PathBuf> {
    if let Some(dsh_home) = std::env::var_os("DSH_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dsh_home));
    }
    user_home_dir().map(|home| home.join(".dsh"))
}

pub fn quick_probe(
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> SourceProbeSummary {
    discover(excluded_external_ids).summary
}

pub fn discover(
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> ProviderDiscoveryResult {
    let root = default_root();
    let Some(root_path) = root else {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(ImportSourceKind::Dsh, None),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    };
    if !root_path.is_dir() {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(ImportSourceKind::Dsh, Some(root_path)),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    }

    let sessions_dir = root_path.join("sessions");
    if !sessions_dir.is_dir() {
        return ProviderDiscoveryResult {
            summary: SourceProbeSummary::unavailable(ImportSourceKind::Dsh, Some(root_path)),
            workspaces: Vec::new(),
            sessions: Vec::new(),
        };
    }

    let ws_meta = load_workspace_metadata(&root_path.join("storages").join("workspace.json"));
    let session_files = collect_dsh_session_files(&sessions_dir);

    let mut sessions = Vec::new();
    let mut active_ws_keys = HashSet::new();

    for file_path in session_files {
        let Ok(Some(parsed)) = parse_dsh_session_file(
            &file_path,
            &ws_meta.archived_session_ids,
            excluded_external_ids,
        ) else {
            continue;
        };
        if parsed.turns.is_empty() {
            continue;
        }

        let ws_hint = ws_meta
            .session_to_workspace
            .get(&parsed.session_id)
            .copied();
        let ws_obj = ws_hint.and_then(|idx| ws_meta.workspaces.get(idx));

        let cwd = parsed
            .cwd
            .clone()
            .filter(|c| !c.trim().is_empty())
            .or_else(|| ws_obj.and_then(|w| w.path.clone()));
        let ws_is_default = ws_obj.is_some_and(|w| w.is_default_bucket);
        if !ws_is_default && cwd.is_some() && !path_is_existing_dir(cwd.as_deref()) {
            continue;
        }

        let first_user = parsed
            .turns
            .iter()
            .find(|t| !t.user_text.is_empty())
            .map(|t| t.user_text.as_str())
            .unwrap_or("");
        let title = parsed
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| default_title_from_text(first_user, "DSH Session"));

        let created_at_ms = parsed
            .created_at_ms
            .or_else(|| parsed.turns.first().map(|t| t.started_at_ms))
            .unwrap_or(0);
        let updated_at_ms = parsed
            .turns
            .last()
            .map(|t| t.finished_at_ms)
            .unwrap_or(created_at_ms);

        if !ws_is_default {
            let ws_key = ws_obj
                .map(|w| w.external_workspace_id.clone())
                .or_else(|| cwd.clone())
                .unwrap_or_default();
            if !ws_key.is_empty() {
                active_ws_keys.insert(ws_key);
            }
        }

        sessions.push(DiscoveredExternalSession {
            provider: ImportSourceKind::Dsh,
            external_session_id: parsed.session_id,
            external_workspace_id: ws_obj.map(|w| w.external_workspace_id.clone()),
            workspace_name_hint: ws_obj.map(|w| w.name.clone()),
            workspace_path_hint: ws_obj.and_then(|w| w.path.clone()),
            title,
            turn_count: parsed.turns.len(),
            created_at_ms,
            updated_at_ms,
            cwd,
        });
    }

    ProviderDiscoveryResult {
        summary: SourceProbeSummary {
            provider: ImportSourceKind::Dsh,
            available: true,
            root_path: Some(root_path),
            workspace_count: active_ws_keys.len(),
            session_count: sessions.len(),
            error: None,
        },
        workspaces: ws_meta.workspaces,
        sessions,
    }
}

pub fn load_transcript(
    external_session_id: &str,
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> Result<ImportedTranscript, String> {
    if excluded_external_ids.contains(&(ImportSourceKind::Dsh, external_session_id.to_owned())) {
        return Err(format!(
            "dsh session {external_session_id} is managed by Tron"
        ));
    }
    let root = default_root()
        .ok_or_else(|| "cannot resolve DSH home directory".to_owned())?;
    let sessions_dir = root.join("sessions");
    if !sessions_dir.is_dir() {
        return Err(format!(
            "dsh sessions directory not found at {}",
            sessions_dir.display()
        ));
    }

    let ws_meta = load_workspace_metadata(&root.join("storages").join("workspace.json"));
    if ws_meta.archived_session_ids.contains(external_session_id) {
        return Err(format!("dsh session {external_session_id} is archived"));
    }

    let mut session_files = collect_dsh_session_files(&sessions_dir);
    session_files.sort_by_key(|path| {
        path.parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            != Some(external_session_id)
    });
    for file_path in session_files {
        let Ok(Some(parsed)) = parse_dsh_session_file(
            &file_path,
            &ws_meta.archived_session_ids,
            excluded_external_ids,
        ) else {
            continue;
        };
        if parsed.session_id == external_session_id {
            if parsed.turns.is_empty() {
                return Err(format!(
                    "dsh session {external_session_id} has no plain-text dialogue"
                ));
            }
            let ws_obj = ws_meta
                .session_to_workspace
                .get(&parsed.session_id)
                .and_then(|idx| ws_meta.workspaces.get(*idx));
            let first_user = parsed
                .turns
                .iter()
                .find(|t| !t.user_text.is_empty())
                .map(|t| t.user_text.as_str())
                .unwrap_or("");
            let title = parsed
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| default_title_from_text(first_user, "DSH Session"));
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
                provider: ImportSourceKind::Dsh,
                external_session_id: parsed.session_id,
                external_workspace_id: ws_obj.map(|w| w.external_workspace_id.clone()),
                title,
                original_cwd: parsed
                    .cwd
                    .filter(|c| !c.trim().is_empty())
                    .or_else(|| ws_obj.and_then(|workspace| workspace.path.clone())),
                created_at_ms,
                updated_at_ms,
                turns: parsed.turns,
                supports_external_binding: parsed.headless_adoptable,
            });
        }
    }

    Err(format!("dsh session not found: {external_session_id}"))
}

struct WorkspaceMetadata {
    workspaces: Vec<DiscoveredExternalWorkspace>,
    session_to_workspace: HashMap<String, usize>,
    archived_session_ids: HashSet<String>,
}

fn load_workspace_metadata(path: &Path) -> WorkspaceMetadata {
    let mut meta = WorkspaceMetadata {
        workspaces: Vec::new(),
        session_to_workspace: HashMap::new(),
        archived_session_ids: HashSet::new(),
    };
    let Ok(bytes) = std::fs::read(path) else {
        return meta;
    };
    let Ok(root) = serde_json::from_slice::<Value>(&bytes) else {
        return meta;
    };

    let default_ws_id = root
        .get("global")
        .and_then(|g| g.get("defaultWorkspaceId"))
        .and_then(Value::as_str)
        .map(str::to_owned);

    if let Some(archived) = root
        .get("global")
        .and_then(|g| g.get("archivedSessionIds"))
        .and_then(Value::as_array)
    {
        for id in archived.iter().filter_map(Value::as_str) {
            meta.archived_session_ids.insert(id.to_owned());
        }
    }

    if let Some(workspaces) = root
        .get("tables")
        .and_then(|t| t.get("workspaces"))
        .and_then(Value::as_object)
    {
        for (ws_id, ws_val) in workspaces {
            if ws_val.get("archived").and_then(Value::as_bool) == Some(true)
                || ws_val.get("deleted").and_then(Value::as_bool) == Some(true)
            {
                if let Some(sids) = ws_val.get("sessionIds").and_then(Value::as_array) {
                    for sid in sids.iter().filter_map(Value::as_str) {
                        meta.archived_session_ids.insert(sid.to_owned());
                    }
                }
                continue;
            }

            let raw_path = ws_val
                .get("path")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(str::to_owned);
            let raw_title = ws_val
                .get("title")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned);

            let is_default = default_ws_id.as_deref() == Some(ws_id.as_str())
                || raw_title.as_deref() == Some("default-workspace")
                || raw_path
                    .as_deref()
                    .map(|p| {
                        p.ends_with("/default-workspace") || p.ends_with("\\default-workspace")
                    })
                    .unwrap_or(false);

            let name = if is_default {
                "Defaults".to_owned()
            } else {
                raw_title
                    .or_else(|| {
                        raw_path.as_deref().and_then(|p| {
                            Path::new(p)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                        })
                    })
                    .unwrap_or_else(|| ws_id.clone())
            };

            let idx = meta.workspaces.len();
            meta.workspaces.push(DiscoveredExternalWorkspace {
                provider: ImportSourceKind::Dsh,
                external_workspace_id: ws_id.clone(),
                name,
                path: if is_default { None } else { raw_path },
                is_default_bucket: is_default,
            });

            if let Some(sids) = ws_val.get("sessionIds").and_then(Value::as_array) {
                for sid in sids.iter().filter_map(Value::as_str) {
                    meta.session_to_workspace.insert(sid.to_owned(), idx);
                }
            }
        }
    }

    meta
}

const SESSION_CANDIDATE_FILES: &[&str] = &[
    "session.v4.jsonl.zstd",
    "session.v3.jsonl.zstd",
    "session.v4.jsonl",
    "session.jsonl",
];

fn find_session_file_in_dir(sess_path: &Path) -> Option<PathBuf> {
    if !sess_path.is_dir() {
        return None;
    }
    SESSION_CANDIDATE_FILES
        .iter()
        .map(|name| sess_path.join(name))
        .find(|candidate| candidate.is_file())
}

fn is_ignored_session_bucket(cwd_path: &Path) -> bool {
    !cwd_path.is_dir()
        || matches!(
            cwd_path.file_name().and_then(|name| name.to_str()),
            Some("archived" | "archived_sessions" | "deleted" | "trash")
        )
}

/// Returns `false` when the local dsh session carries an agent preset or metadata
/// that `dsh --profile headless` explicitly refuses to adopt.
pub(crate) fn is_headless_adoptable_session(external_session_id: &str) -> bool {
    let trimmed = external_session_id.trim();
    if trimmed.is_empty() {
        return true;
    }
    let Some(root) = default_root() else {
        return true;
    };
    let sessions_dir = root.join("sessions");
    let Ok(cwd_dirs) = std::fs::read_dir(&sessions_dir) else {
        return true;
    };
    for cwd_entry in cwd_dirs.flatten() {
        let cwd_path = cwd_entry.path();
        if is_ignored_session_bucket(&cwd_path) {
            continue;
        }
        let Some(file_path) = find_session_file_in_dir(&cwd_path.join(trimmed)) else {
            continue;
        };
        if let Some(adoptable) = inspect_headless_adoptability(&file_path, trimmed) {
            return adoptable;
        }
    }
    true
}

fn inspect_headless_adoptability(path: &Path, expected_session_id: &str) -> Option<bool> {
    let file = File::open(path).ok()?;
    let is_zstd = path.extension().and_then(|e| e.to_str()) == Some("zstd");
    if is_zstd {
        let decoder = zstd::stream::read::Decoder::new(BufReader::new(file)).ok()?;
        let mut reader = BufReader::new(decoder);
        inspect_headless_adoptability_stream(&mut reader, expected_session_id)
    } else {
        let mut reader = BufReader::new(file);
        inspect_headless_adoptability_stream(&mut reader, expected_session_id)
    }
}

fn inspect_headless_adoptability_stream<R: BufRead>(
    reader: &mut R,
    expected_session_id: &str,
) -> Option<bool> {
    let mut saw_session = false;
    let mut has_agent_preset = false;
    let mut is_subagent = false;
    let mut has_cwd = false;
    let mut line = Vec::new();
    loop {
        match super::types::read_jsonl_line(reader, &mut line) {
            Ok(true) => {}
            _ => break,
        }
        let Ok(val) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };
        match val.get("type").and_then(Value::as_str).unwrap_or("") {
            "session" => {
                if val.get("id").and_then(Value::as_str) != Some(expected_session_id) {
                    return None;
                }
                saw_session = true;
                if val.get("agentPreset").is_some_and(|v| !v.is_null()) {
                    has_agent_preset = true;
                }
                if val.get("origin").and_then(Value::as_str) == Some("subagent") {
                    is_subagent = true;
                }
                has_cwd = val
                    .get("cwd")
                    .and_then(Value::as_str)
                    .is_some_and(|c| !c.trim().is_empty());
            }
            "agent-preset/selected" => {
                has_agent_preset = true;
            }
            _ => {}
        }
    }
    saw_session.then_some(!has_agent_preset && !is_subagent && has_cwd)
}

fn collect_dsh_session_files(sessions_dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(cwd_dirs) = std::fs::read_dir(sessions_dir) else {
        return out;
    };
    for cwd_entry in cwd_dirs.flatten() {
        let cwd_path = cwd_entry.path();
        if is_ignored_session_bucket(&cwd_path) {
            continue;
        }
        let Ok(sess_dirs) = std::fs::read_dir(&cwd_path) else {
            continue;
        };
        for sess_entry in sess_dirs.flatten() {
            if let Some(candidate) = find_session_file_in_dir(&sess_entry.path()) {
                out.push(candidate);
            }
        }
    }
    out
}

struct ParsedDshSession {
    session_id: String,
    cwd: Option<String>,
    created_at_ms: Option<i64>,
    title: Option<String>,
    turns: Vec<ImportedTurn>,
    headless_adoptable: bool,
}

fn parse_dsh_session_file(
    path: &Path,
    archived_session_ids: &HashSet<String>,
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> Result<Option<ParsedDshSession>, String> {
    let file = File::open(path)
        .map_err(|e| format!("failed to open dsh session {}: {e}", path.display()))?;
    let is_zstd = path.extension().and_then(|e| e.to_str()) == Some("zstd");

    if is_zstd {
        let decoder = zstd::stream::read::Decoder::new(BufReader::new(file))
            .map_err(|e| format!("failed to init zstd decoder for {}: {e}", path.display()))?;
        let mut reader = BufReader::new(decoder);
        parse_dsh_stream(&mut reader, archived_session_ids, excluded_external_ids)
    } else {
        let mut reader = BufReader::new(file);
        parse_dsh_stream(&mut reader, archived_session_ids, excluded_external_ids)
    }
}

fn parse_dsh_stream<R: BufRead>(
    reader: &mut R,
    archived_session_ids: &HashSet<String>,
    excluded_external_ids: &HashSet<(ImportSourceKind, String)>,
) -> Result<Option<ParsedDshSession>, String> {
    let mut session_id: Option<String> = None;
    let mut cwd: Option<String> = None;
    let mut created_at_ms: Option<i64> = None;
    let mut title: Option<String> = None;
    let mut has_agent_preset = false;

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
        let read = super::types::read_jsonl_line(reader, &mut line)
            .map_err(|error| format!("failed to read session JSONL: {error}"))?;
        if !read {
            break;
        }
        let Ok(val) = serde_json::from_slice::<Value>(&line) else {
            continue;
        };

        let event_type = val.get("type").and_then(Value::as_str).unwrap_or("");
        let event_time = val.get("time").and_then(Value::as_i64).unwrap_or(0);

        match event_type {
            "plugin:eliteforge-external/workspace"
            | "eliteforge-external-workspace"
            | "eliteforge_workspace_ready" => return Ok(None),
            "session" => {
                if val.get("archived").and_then(Value::as_bool) == Some(true)
                    || val.get("deleted").and_then(Value::as_bool) == Some(true)
                {
                    return Ok(None);
                }
                let delegation_depth = val
                    .get("delegationDepth")
                    .and_then(Value::as_i64)
                    .unwrap_or(0);
                if delegation_depth != 0 {
                    return Ok(None);
                }
                if val
                    .get("parentSession")
                    .is_some_and(|value| !value.is_null() && value.as_str() != Some(""))
                {
                    return Ok(None);
                }
                if val.get("origin").and_then(Value::as_str) == Some("subagent") {
                    return Ok(None);
                }

                let Some(sid) = val.get("id").and_then(Value::as_str) else {
                    return Ok(None);
                };
                if archived_session_ids.contains(sid)
                    || excluded_external_ids.contains(&(ImportSourceKind::Dsh, sid.to_owned()))
                {
                    return Ok(None);
                }
                if val.get("agentPreset").is_some_and(|v| !v.is_null()) {
                    has_agent_preset = true;
                }
                let raw_cwd = val.get("cwd").and_then(Value::as_str).map(str::to_owned);
                if let Some(ref c) = raw_cwd
                    && is_tron_managed_cwd(c)
                {
                    return Ok(None);
                }

                session_id = Some(sid.to_owned());
                cwd = raw_cwd;
                created_at_ms = val.get("createdAt").and_then(Value::as_i64);
            }
            "agent-preset/selected" => {
                has_agent_preset = true;
            }
            "session/title" => {
                if let Some(t) = val
                    .get("data")
                    .and_then(|d| d.get("title"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                {
                    title = Some(t.to_owned());
                }
            }
            "turn/start" => {
                if !cur_user.is_empty() || !cur_assistant.is_empty() {
                    flush_turn(
                        &mut turns,
                        &mut cur_user,
                        &mut cur_assistant,
                        cur_start_ms,
                        cur_finish_ms,
                    );
                }
                cur_start_ms = event_time;
                cur_finish_ms = event_time;
            }
            "turn/end" => {
                cur_finish_ms = event_time.max(cur_finish_ms);
            }
            "user/message" => {
                let Some(data) = val.get("data") else {
                    continue;
                };
                let source_kind = data
                    .get("source")
                    .and_then(|s| s.get("kind"))
                    .and_then(Value::as_str)
                    .unwrap_or("user");
                if matches!(
                    source_kind,
                    "agent-instructions" | "runtime-context" | "system"
                ) {
                    continue;
                }
                let text = extract_dsh_content_text(data.get("content"));
                if !text.is_empty() {
                    if cur_start_ms == 0 {
                        cur_start_ms = event_time;
                    }
                    cur_finish_ms = event_time.max(cur_finish_ms);
                    cur_user.push(text);
                }
            }
            "assistant/message" => {
                let Some(data) = val.get("data") else {
                    continue;
                };
                let content = data
                    .get("message")
                    .and_then(|m| m.get("content"))
                    .or_else(|| data.get("content"));
                let text = extract_dsh_content_text(content);
                if !text.is_empty() {
                    if cur_start_ms == 0 {
                        cur_start_ms = event_time;
                    }
                    cur_finish_ms = event_time.max(cur_finish_ms);
                    cur_assistant.push(text);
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

    let Some(sid) = session_id else {
        return Ok(None);
    };

    let headless_adoptable =
        !has_agent_preset && cwd.as_deref().is_some_and(|c| !c.trim().is_empty());

    Ok(Some(ParsedDshSession {
        session_id: sid,
        cwd,
        created_at_ms,
        title,
        turns,
        headless_adoptable,
    }))
}

fn is_tron_managed_cwd(cwd: &str) -> bool {
    let norm = cwd.replace('\\', "/");
    norm.contains("/.tron/tron.workspaces")
}

fn is_dsh_injected_notice(text: &str) -> bool {
    text.starts_with("<system-reminder>")
        || text.starts_with("Time sampled while preparing turn ")
        || text.starts_with("[model changed:")
}

fn extract_dsh_content_text(content: Option<&Value>) -> String {
    let Some(content) = content else {
        return String::new();
    };
    if let Some(s) = content.as_str() {
        let trimmed = s.trim();
        if is_dsh_injected_notice(trimmed) {
            return String::new();
        }
        return trimmed.to_owned();
    }
    let Some(arr) = content.as_array() else {
        return String::new();
    };
    let mut parts = Vec::new();
    for item in arr {
        if item.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let Some(text) = item.get("text").and_then(Value::as_str) else {
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() || is_dsh_injected_notice(trimmed) {
            continue;
        }
        parts.push(trimmed.to_owned());
    }
    parts.join("\n\n")
}
