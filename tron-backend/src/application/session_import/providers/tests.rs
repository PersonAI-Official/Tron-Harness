use super::grouping::{group_discovered_sessions, normalize_path};
use super::types::{
    DiscoveredExternalSession, DiscoveredExternalWorkspace, ImportSourceKind,
    MAX_MESSAGE_TEXT_BYTES, truncate_message_text,
};
use super::{discover_all, load_transcript, quick_probe};
use rusqlite::Connection;
use serde_json::json;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use tempfile::tempdir;

fn write_zstd_jsonl(path: &Path, lines: &[String]) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = zstd::stream::write::Encoder::new(file, 3).unwrap();
    for line in lines {
        writeln!(encoder, "{line}").unwrap();
    }
    encoder.finish().unwrap();
}

struct ScopedEnv(Vec<(&'static str, Option<std::ffi::OsString>)>);

impl ScopedEnv {
    fn set(key: &'static str, value: &std::ffi::OsStr) -> Self {
        let previous = std::env::var_os(key);
        unsafe { std::env::set_var(key, value) };
        Self(vec![(key, previous)])
    }
}

impl Drop for ScopedEnv {
    fn drop(&mut self) {
        for (key, value) in self.0.drain(..) {
            unsafe {
                if let Some(value) = value {
                    std::env::set_var(key, value);
                } else {
                    std::env::remove_var(key);
                }
            }
        }
    }
}

#[test]
fn truncate_message_caps_at_256kib_utf8_safe() {
    let big = "中".repeat(120_000); // 360 KB UTF-8
    let truncated = truncate_message_text(&big);
    assert!(truncated.len() <= MAX_MESSAGE_TEXT_BYTES);
    assert!(truncated.ends_with("[truncated: message exceeded 256 KiB]"));
}

#[test]
fn opencode_filters_and_plain_text_extraction() {
    let dir = tempdir().unwrap();
    let _env = ScopedEnv::set("XDG_DATA_HOME", dir.path().as_os_str());
    let proj_dir = dir.path().join("my-app");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let proj_str = proj_dir.to_string_lossy().into_owned();

    let db_path = dir.path().join("opencode.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "
        CREATE TABLE project (id TEXT PRIMARY KEY, worktree TEXT NOT NULL, name TEXT, time_archived INTEGER);
        CREATE TABLE session_v2 (
            id TEXT PRIMARY KEY, project_id TEXT NOT NULL, parent_id TEXT, fork_session_id TEXT,
            directory TEXT NOT NULL, title TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
            time_archived INTEGER
        );
        CREATE TABLE session_message (
            id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL, seq INTEGER NOT NULL,
            time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL, data TEXT NOT NULL
        );
        CREATE TABLE session_part (
            message_id TEXT NOT NULL, session_id TEXT NOT NULL, ordinal INTEGER NOT NULL,
            type TEXT NOT NULL, data TEXT NOT NULL
        );
        ",
    )
    .unwrap();

    conn.execute(
        "INSERT INTO project (id, worktree, name, time_archived) VALUES (?1, ?2, ?3, NULL)",
        ("proj-1", &proj_str, "My App"),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO project (id, worktree, name, time_archived) VALUES ('global', '/', NULL, NULL)",
        [],
    )
    .unwrap();

    // Valid root session
    conn.execute(
        "INSERT INTO session_v2 VALUES ('oc-root', 'proj-1', NULL, NULL, ?1, 'Hello OpenCode', 1700000000000, 1700000005000, NULL)",
        [&proj_str],
    )
    .unwrap();
    // Archived session (must be excluded)
    conn.execute(
        "INSERT INTO session_v2 VALUES ('oc-arch', 'proj-1', NULL, NULL, ?1, 'Archived', 1700000000000, 1700000005000, 1700000009000)",
        [&proj_str],
    )
    .unwrap();
    // Child session (must be excluded)
    conn.execute(
        "INSERT INTO session_v2 VALUES ('oc-child', 'proj-1', 'oc-root', NULL, ?1, 'Child', 1700000000000, 1700000005000, NULL)",
        [&proj_str],
    )
    .unwrap();
    // Forked session (must be excluded)
    conn.execute(
        "INSERT INTO session_v2 VALUES ('oc-fork', 'proj-1', NULL, 'oc-root', ?1, 'Fork', 1700000000000, 1700000005000, NULL)",
        [&proj_str],
    )
    .unwrap();
    // Empty tool-only session (must be excluded)
    conn.execute(
        "INSERT INTO session_v2 VALUES ('oc-empty', 'proj-1', NULL, NULL, ?1, 'Empty', 1700000000000, 1700000005000, NULL)",
        [&proj_str],
    )
    .unwrap();
    // Tron-managed loopback session (must be excluded)
    conn.execute(
        "INSERT INTO session_v2 VALUES ('oc-tron', 'global', NULL, NULL, '/', 'Loopback', 1700000000000, 1700000005000, NULL)",
        [],
    )
    .unwrap();

    // Messages for oc-root: user + assistant with reasoning/tool blocks + second assistant segment
    conn.execute(
        "INSERT INTO session_message VALUES ('m1', 'oc-root', 'user', 1, 1700000001000, 1700000001000, ?1)",
        [json!({"text": "Explain Rust ownership"}).to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_message VALUES ('m2', 'oc-root', 'assistant', 2, 1700000002000, 1700000002500, ?1)",
        [json!({
            "content": [
                {"type": "reasoning", "text": "internal thinking"},
                {"type": "tool-call", "name": "bash"},
                {"type": "text", "text": "Each value has a single owner."}
            ]
        })
        .to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO session_message VALUES ('m3', 'oc-root', 'assistant', 3, 1700000003000, 1700000004000, ?1)",
        [json!({"content": "Ownership moves on assignment."}).to_string()],
    )
    .unwrap();

    // Messages for oc-empty (only tool-call, no plain text)
    conn.execute(
        "INSERT INTO session_message VALUES ('m4', 'oc-empty', 'assistant', 1, 1700000001000, 1700000001000, ?1)",
        [json!({"content": [{"type": "tool-call", "name": "read"}]}).to_string()],
    )
    .unwrap();
    // Messages for oc-tron
    conn.execute(
        "INSERT INTO session_message VALUES ('m5', 'oc-tron', 'user', 1, 1700000001000, 1700000001000, ?1)",
        [json!({"text": "managed by tron"}).to_string()],
    )
    .unwrap();
}

#[test]
fn codex_filters_wrapper_stripping_and_truncated_jsonl() {
    let dir = tempdir().unwrap();
    let _env = ScopedEnv::set("CODEX_HOME", dir.path().as_os_str());
    let work_dir = dir.path().join("workspace");
    std::fs::create_dir_all(&work_dir).unwrap();
    let work_str = work_dir.to_string_lossy().into_owned();

    let rollout_valid = dir.path().join("sessions/2026/12/04/rollout-valid.jsonl");
    std::fs::create_dir_all(rollout_valid.parent().unwrap()).unwrap();
    let mut f = std::fs::File::create(&rollout_valid).unwrap();
    writeln!(f, "{}", json!({"timestamp":"2026-12-04T01:00:00Z","type":"session_meta","payload":{"id":"cx-root","cwd":&work_str,"source":"vscode"}})).unwrap();
    writeln!(f, "{}", json!({"timestamp":"2026-12-04T01:00:01Z","type":"event_msg","payload":{"type":"task_started"}})).unwrap();
    writeln!(f, "{}", json!({"timestamp":"2026-12-04T01:00:02Z","type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"system prompt"}]}})).unwrap();
    writeln!(f, "{}", json!({"timestamp":"2026-12-04T01:00:03Z","type":"response_item","payload":{"type":"message","role":"user","content":[
        {"type":"input_text","text":"# AGENTS.md instructions for repo"},
        {"type":"input_text","text":"<environment_context>cwd=/tmp</environment_context>"},
        {"type":"input_text","text":"Fix the bug"}
    ]}})).unwrap();
    writeln!(f, "{}", json!({"timestamp":"2026-12-04T01:00:04Z","type":"response_item","payload":{"type":"reasoning","summary":[]}})).unwrap();
    writeln!(f, "{}", json!({"timestamp":"2026-12-04T01:00:05Z","type":"response_item","payload":{"type":"function_call","name":"bash","arguments":"{}"}})).unwrap();
    writeln!(f, "{}", json!({"timestamp":"2026-12-04T01:00:06Z","type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Bug fixed."}]}})).unwrap();
    // Simulate Codex actively writing a truncated trailing line
    write!(
        f,
        "{{\"timestamp\":\"2026-12-04T01:00:07Z\",\"type\":\"resp"
    )
    .unwrap();

    let rollout_archived = dir.path().join("archived_sessions/rollout-arch.jsonl");
    std::fs::create_dir_all(rollout_archived.parent().unwrap()).unwrap();
    std::fs::write(&rollout_archived, "{}\n").unwrap();

    let db_path = dir.path().join("state_5.sqlite");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch(
        "
        CREATE TABLE projects (id TEXT PRIMARY KEY, name TEXT NOT NULL, position INTEGER NOT NULL);
        CREATE TABLE project_roots (project_id TEXT NOT NULL, position INTEGER NOT NULL, path TEXT NOT NULL);
        CREATE TABLE thread_spawn_edges (parent_thread_id TEXT NOT NULL, child_thread_id TEXT NOT NULL PRIMARY KEY, status TEXT NOT NULL);
        CREATE TABLE threads (
            id TEXT PRIMARY KEY, rollout_path TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL,
            source TEXT NOT NULL, cwd TEXT NOT NULL, title TEXT NOT NULL, archived INTEGER NOT NULL DEFAULT 0,
            archived_at INTEGER, created_at_ms INTEGER, updated_at_ms INTEGER, first_user_message TEXT NOT NULL DEFAULT '',
            preview TEXT NOT NULL DEFAULT '', project_id TEXT, has_user_event INTEGER NOT NULL DEFAULT 0,
            attached_thread_parent_id TEXT
        );
        ",
    )
    .unwrap();

    conn.execute("INSERT INTO projects VALUES ('p1', 'Workspace', 0)", [])
        .unwrap();
    conn.execute(
        "INSERT INTO project_roots VALUES ('p1', 0, ?1)",
        [&work_str],
    )
    .unwrap();

    conn.execute(
        "INSERT INTO threads VALUES ('cx-root', ?1, 1700000000, 1700000010, 'vscode', ?2, 'Fix bug', 0, NULL, 1700000000000, 1700000010000, 'Fix the bug', 'Fix the bug', 'p1', 1, NULL)",
        (rollout_valid.to_string_lossy().as_ref(), &work_str),
    )
    .unwrap();
    // Archived
    conn.execute(
        "INSERT INTO threads VALUES ('cx-arch', ?1, 1700000000, 1700000010, 'vscode', ?2, 'Arch', 1, 1700000010, 1700000000000, 1700000010000, 'hi', 'hi', 'p1', 1, NULL)",
        (rollout_archived.to_string_lossy().as_ref(), &work_str),
    )
    .unwrap();
    // Subagent spawn edge
    conn.execute(
        "INSERT INTO threads VALUES ('cx-child', ?1, 1700000000, 1700000010, 'subagent', ?2, 'Child', 0, NULL, 1700000000000, 1700000010000, 'hi', 'hi', 'p1', 1, NULL)",
        (rollout_valid.to_string_lossy().as_ref(), &work_str),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO thread_spawn_edges VALUES ('cx-root', 'cx-child', 'completed')",
        [],
    )
    .unwrap();
    // Attached child thread
    conn.execute(
        "INSERT INTO threads VALUES ('cx-attached', ?1, 1700000000, 1700000010, 'vscode', ?2, 'Attached', 0, NULL, 1700000000000, 1700000010000, 'hi', 'hi', 'p1', 1, 'cx-root')",
        (rollout_valid.to_string_lossy().as_ref(), &work_str),
    )
    .unwrap();
}

#[test]
fn dsh_zstd_filters_and_anti_loopback() {
    let dir = tempdir().unwrap();
    let _env = ScopedEnv::set("DSH_HOME", dir.path().as_os_str());
    let proj_dir = dir.path().join("repo");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let proj_str = proj_dir.to_string_lossy().into_owned();

    // workspace.json
    let storages_dir = dir.path().join("storages");
    std::fs::create_dir_all(&storages_dir).unwrap();
    std::fs::write(
        storages_dir.join("workspace.json"),
        json!({
            "global": {
                "defaultWorkspaceId": "ws-default",
                "archivedSessionIds": ["dsh-archived"]
            },
            "tables": {
                "workspaces": {
                    "ws-repo": { "title": "repo", "path": &proj_str, "sessionIds": ["dsh-root"] },
                    "ws-default": { "title": "default-workspace", "path": "/tmp/default-workspace", "sessionIds": ["dsh-def"] }
                }
            }
        })
        .to_string(),
    )
    .unwrap();

    // Valid root zstd session
    write_zstd_jsonl(
        &dir.path().join("sessions/repo/dsh-root/session.v4.jsonl.zstd"),
        &[
            json!({"type":"session","version":4,"id":"dsh-root","createdAt":1700000000000i64,"cwd":&proj_str,"delegationDepth":0}).to_string(),
            json!({"type":"turn/start","seq":1,"time":1700000001000i64,"data":{"turn":1}}).to_string(),
            json!({"type":"user/message","seq":2,"time":1700000001010i64,"data":{"source":{"kind":"agent-instructions"},"content":[{"type":"text","text":"AGENTS.md"}]}}).to_string(),
            json!({"type":"user/message","seq":3,"time":1700000001020i64,"data":{"source":{"kind":"user"},"content":[{"type":"text","text":"Hello DSH"}]}}).to_string(),
            json!({"type":"session/title","seq":4,"time":1700000001030i64,"data":{"title":"DSH Greeting"}}).to_string(),
            json!({"type":"assistant/message","seq":5,"time":1700000002000i64,"data":{"message":{"role":"assistant","content":[{"type":"reasoning","text":"hmm"},{"type":"text","text":"Hi there!"},{"type":"tool-call","name":"bash"}]}}}).to_string(),
            json!({"type":"turn/end","seq":6,"time":1700000003000i64,"data":{"turn":1}}).to_string(),
        ],
    );

    // Archived session in workspace.json
    write_zstd_jsonl(
        &dir.path().join("sessions/repo/dsh-archived/session.v4.jsonl.zstd"),
        &[
            json!({"type":"session","version":4,"id":"dsh-archived","createdAt":1700000000000i64,"cwd":&proj_str,"delegationDepth":0}).to_string(),
            json!({"type":"user/message","seq":1,"time":1700000001000i64,"data":{"source":{"kind":"user"},"content":[{"type":"text","text":"archived"}]}}).to_string(),
        ],
    );

    // Subagent session (delegationDepth = 1)
    write_zstd_jsonl(
        &dir.path().join("sessions/repo/dsh-sub/session.v4.jsonl.zstd"),
        &[
            json!({"type":"session","version":4,"id":"dsh-sub","createdAt":1700000000000i64,"cwd":&proj_str,"delegationDepth":1,"parentSession":"dsh-root","origin":"subagent"}).to_string(),
            json!({"type":"user/message","seq":1,"time":1700000001000i64,"data":{"source":{"kind":"user"},"content":[{"type":"text","text":"subtask"}]}}).to_string(),
        ],
    );

    // Loopback session (Tron workspace binding marker)
    write_zstd_jsonl(
        &dir.path().join("sessions/repo/dsh-loopback/session.v4.jsonl.zstd"),
        &[
            json!({"type":"session","version":4,"id":"dsh-loopback","createdAt":1700000000000i64,"cwd":&proj_str,"delegationDepth":0}).to_string(),
            json!({"type":"plugin:eliteforge-external/workspace","ignorable":true,"data":{"version":1}}).to_string(),
            json!({"type":"user/message","seq":1,"time":1700000001000i64,"data":{"source":{"kind":"user"},"content":[{"type":"text","text":"loopback"}]}}).to_string(),
        ],
    );

    // Default workspace session
    write_zstd_jsonl(
        &dir.path().join("sessions/def/dsh-def/session.v4.jsonl.zstd"),
        &[
            json!({"type":"session","version":4,"id":"dsh-def","createdAt":1700000000000i64,"cwd":"/tmp","delegationDepth":0}).to_string(),
            json!({"type":"user/message","seq":1,"time":1700000001000i64,"data":{"source":{"kind":"user"},"content":[{"type":"text","text":"quick question"}]}}).to_string(),
        ],
    );
}

#[test]
fn cross_tool_same_directory_merges_into_single_group() {
    let dir = tempdir().unwrap();
    let shared_repo = dir.path().join("shared-project");
    std::fs::create_dir_all(&shared_repo).unwrap();
    let shared_str = shared_repo.to_string_lossy().into_owned();
    let unnormalized = format!("{shared_str}/./sub/..");

    let workspaces = vec![
        DiscoveredExternalWorkspace {
            provider: ImportSourceKind::OpenCode,
            external_workspace_id: "oc-ws".to_owned(),
            name: "shared-project".to_owned(),
            path: Some(shared_str.clone()),
            is_default_bucket: false,
        },
        DiscoveredExternalWorkspace {
            provider: ImportSourceKind::Dsh,
            external_workspace_id: "dsh-ws".to_owned(),
            name: "shared-project".to_owned(),
            path: Some(unnormalized.clone()),
            is_default_bucket: false,
        },
    ];

    let sessions = vec![
        DiscoveredExternalSession {
            provider: ImportSourceKind::OpenCode,
            external_session_id: "s1".to_owned(),
            external_workspace_id: Some("oc-ws".to_owned()),
            workspace_name_hint: Some("shared-project".to_owned()),
            workspace_path_hint: Some(shared_str.clone()),
            title: "OC".to_owned(),
            turn_count: 1,
            created_at_ms: 100,
            updated_at_ms: 200,
            cwd: Some(shared_str.clone()),
        },
        DiscoveredExternalSession {
            provider: ImportSourceKind::Codex,
            external_session_id: "s2".to_owned(),
            external_workspace_id: None,
            workspace_name_hint: None,
            workspace_path_hint: None,
            title: "CX".to_owned(),
            turn_count: 1,
            created_at_ms: 100,
            updated_at_ms: 300,
            cwd: Some(unnormalized),
        },
        DiscoveredExternalSession {
            provider: ImportSourceKind::Dsh,
            external_session_id: "s3".to_owned(),
            external_workspace_id: Some("dsh-ws".to_owned()),
            workspace_name_hint: Some("shared-project".to_owned()),
            workspace_path_hint: Some(shared_str.clone()),
            title: "DSH".to_owned(),
            turn_count: 1,
            created_at_ms: 100,
            updated_at_ms: 400,
            cwd: Some(shared_str.clone()),
        },
    ];

    let groups = group_discovered_sessions(&workspaces, sessions);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].canonical_path, normalize_path(&shared_str));
    assert_eq!(
        groups[0].providers,
        vec![
            ImportSourceKind::OpenCode,
            ImportSourceKind::Codex,
            ImportSourceKind::Dsh
        ]
    );
    assert_eq!(groups[0].sessions.len(), 3);
    assert_eq!(groups[0].sessions[0].external_session_id, "s3");
}
