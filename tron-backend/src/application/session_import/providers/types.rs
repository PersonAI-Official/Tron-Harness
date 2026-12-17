use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

/// Maximum UTF-8 byte length for any single imported user or assistant message.
pub const MAX_MESSAGE_TEXT_BYTES: usize = 256 * 1024;
const TRUNCATION_SUFFIX: &str = "\n\n[truncated: message exceeded 256 KiB]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportSourceKind {
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "dsh")]
    Dsh,
}

impl ImportSourceKind {
    pub const ALL: [ImportSourceKind; 3] = [
        ImportSourceKind::OpenCode,
        ImportSourceKind::Codex,
        ImportSourceKind::Dsh,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::Codex => "codex",
            Self::Dsh => "dsh",
        }
    }
}

impl fmt::Display for ImportSourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ImportSourceKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "opencode" => Ok(Self::OpenCode),
            "codex" => Ok(Self::Codex),
            "dsh" => Ok(Self::Dsh),
            other => Err(format!("unknown import source kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceProbeSummary {
    pub provider: ImportSourceKind,
    pub available: bool,
    pub root_path: Option<PathBuf>,
    pub workspace_count: usize,
    pub session_count: usize,
    pub error: Option<String>,
}

impl SourceProbeSummary {
    pub fn unavailable(provider: ImportSourceKind, root_path: Option<PathBuf>) -> Self {
        Self {
            provider,
            available: false,
            root_path,
            workspace_count: 0,
            session_count: 0,
            error: None,
        }
    }

    pub fn with_error(
        provider: ImportSourceKind,
        root_path: Option<PathBuf>,
        error: impl Into<String>,
    ) -> Self {
        Self {
            provider,
            available: false,
            root_path,
            workspace_count: 0,
            session_count: 0,
            error: Some(error.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredExternalWorkspace {
    pub provider: ImportSourceKind,
    pub external_workspace_id: String,
    pub name: String,
    pub path: Option<String>,
    pub is_default_bucket: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredExternalSession {
    pub provider: ImportSourceKind,
    pub external_session_id: String,
    pub external_workspace_id: Option<String>,
    pub workspace_name_hint: Option<String>,
    pub workspace_path_hint: Option<String>,
    pub title: String,
    pub turn_count: usize,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub cwd: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ProviderDiscoveryResult {
    pub summary: SourceProbeSummary,
    pub workspaces: Vec<DiscoveredExternalWorkspace>,
    pub sessions: Vec<DiscoveredExternalSession>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedTurn {
    pub started_at_ms: i64,
    pub finished_at_ms: i64,
    pub user_text: String,
    pub assistant_text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedTranscript {
    pub provider: ImportSourceKind,
    pub external_session_id: String,
    pub external_workspace_id: Option<String>,
    pub title: String,
    pub original_cwd: Option<String>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub turns: Vec<ImportedTurn>,
    pub supports_external_binding: bool,
}

/// Cap any single message text at 256 KiB (UTF-8 boundary safe) with a truncation suffix.
pub fn read_jsonl_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    const MAX_LINE_BYTES: usize = 8 * 1024 * 1024;
    line.clear();
    let mut oversized = false;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(!line.is_empty());
        }
        let newline = available.iter().position(|byte| *byte == b'\n');
        let consumed = newline.map_or(available.len(), |index| index + 1);
        if !oversized {
            if line.len() + consumed <= MAX_LINE_BYTES {
                line.extend_from_slice(&available[..consumed]);
            } else {
                line.clear();
                oversized = true;
            }
        }
        reader.consume(consumed);
        if newline.is_some() {
            return Ok(true);
        }
    }
}

pub fn truncate_message_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.len() <= MAX_MESSAGE_TEXT_BYTES {
        return trimmed.to_owned();
    }
    let budget = MAX_MESSAGE_TEXT_BYTES.saturating_sub(TRUNCATION_SUFFIX.len());
    let mut end = budget.min(trimmed.len());
    while end > 0 && !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = String::with_capacity(end + TRUNCATION_SUFFIX.len());
    out.push_str(trimmed[..end].trim_end());
    out.push_str(TRUNCATION_SUFFIX);
    out
}

/// Derive a fallback session title from the first non-empty line of plain text.
pub fn default_title_from_text(text: &str, fallback: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            return truncate_chars(trimmed, 80);
        }
    }
    fallback.to_owned()
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Open a SQLite database strictly read-only with bounded busy timeout and query_only PRAGMA.
pub fn open_sqlite_readonly(path: &Path) -> Result<Connection, String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)
        .map_err(|err| format!("failed to open sqlite {}: {err}", path.display()))?;
    let _ = conn.busy_timeout(Duration::from_millis(500));
    let _ = conn.execute_batch("PRAGMA query_only = ON;");
    Ok(conn)
}

/// Whether an external provider database has `table`. Provider databases are
/// always SQLite; the driver-level `PRAGMA table_info` probe reports no columns
/// for a missing table and needs no catalog-table query.
pub fn table_exists(conn: &Connection, table: &str) -> bool {
    !table_columns(conn, table).is_empty()
}

pub fn table_columns(conn: &Connection, table: &str) -> HashSet<String> {
    let mut cols = HashSet::new();
    let sql = format!("PRAGMA table_info(\"{}\")", table.replace('"', "\"\""));
    if let Ok(mut stmt) = conn.prepare(&sql)
        && let Ok(rows) = stmt.query_map([], |row| row.get::<_, String>(1))
    {
        for col in rows.flatten() {
            cols.insert(col);
        }
    }
    cols
}

pub fn user_home_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    } else {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

pub fn path_is_existing_dir(path: Option<&str>) -> bool {
    path.map(|p| !p.trim().is_empty() && Path::new(p).is_dir())
        .unwrap_or(false)
}

/// Normalize timestamp values that may be in seconds or milliseconds into milliseconds.
pub fn normalize_epoch_ms(raw: i64) -> i64 {
    if raw > 0 && raw < 10_000_000_000 {
        raw.saturating_mul(1000)
    } else {
        raw
    }
}

/// Parse an ISO-8601 timestamp string (e.g. `2026-11-23T09:16:46.395Z`) into epoch ms.
pub fn parse_iso_timestamp_ms(raw: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.timestamp_millis())
}
