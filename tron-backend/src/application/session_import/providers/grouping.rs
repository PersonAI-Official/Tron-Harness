use super::types::{
    DiscoveredExternalSession, DiscoveredExternalWorkspace, ImportSourceKind, user_home_dir,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MergedWorkspaceGroup {
    pub group_key: String,
    pub display_name: String,
    pub canonical_path: Option<String>,
    pub is_default_bucket: bool,
    pub providers: Vec<ImportSourceKind>,
    pub sessions: Vec<DiscoveredExternalSession>,
}

/// Normalize a local directory path for cross-tool workspace grouping.
///
/// Uses `std::fs::canonicalize` when the directory exists on disk to resolve symlinks and
/// case-insensitive filesystem differences; falls back to lexical normalization otherwise.
pub fn normalize_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let cleaned = lexical_clean_path(trimmed);
    let path = Path::new(&cleaned);
    if path.is_dir()
        && let Ok(canonical) = crate::shared::path::canonicalize(path)
    {
        return Some(clean_path_string(&canonical));
    }
    Some(cleaned)
}

fn clean_path_string(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_owned();
    }
    while s.len() > 1 && s.ends_with('/') {
        s.pop();
    }
    s
}

fn lexical_clean_path(raw: &str) -> String {
    let normalized = raw.replace('\\', "/");
    let path = Path::new(&normalized);
    let mut parts: Vec<String> = Vec::new();
    let mut has_root = normalized.starts_with('/');
    let mut prefix_str: Option<String> = None;

    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                prefix_str = Some(p.as_os_str().to_string_lossy().replace('\\', "/"));
            }
            Component::RootDir => {
                has_root = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if let Some(last) = parts.last()
                    && last != ".."
                {
                    parts.pop();
                } else if !has_root {
                    parts.push("..".to_owned());
                }
            }
            Component::Normal(seg) => {
                parts.push(seg.to_string_lossy().into_owned());
            }
        }
    }

    let mut out = String::new();
    if let Some(prefix) = prefix_str {
        out.push_str(&prefix);
    }
    if has_root {
        out.push('/');
    }
    out.push_str(&parts.join("/"));
    if out.is_empty() { ".".to_owned() } else { out }
}

/// Determine whether a canonical path / workspace hint should be routed to the single `Defaults` bucket.
pub fn should_use_default_bucket(
    canonical_path: Option<&str>,
    workspace_hint: Option<&DiscoveredExternalWorkspace>,
) -> bool {
    if let Some(ws) = workspace_hint
        && ws.is_default_bucket
    {
        return true;
    }
    let Some(path) = canonical_path else {
        return true;
    };
    if path == "/" || path == "/tmp" || path == "/private/tmp" || path == "/var/tmp" {
        return true;
    }
    if let Some(home) = user_home_dir()
        && let Some(norm_home) = normalize_path(&home.to_string_lossy())
        && path == norm_home
    {
        return true;
    }
    false
}

struct GroupAcc {
    group_key: String,
    display_name: Option<String>,
    canonical_path: Option<String>,
    is_default_bucket: bool,
    providers: BTreeSet<ImportSourceKind>,
    sessions: Vec<DiscoveredExternalSession>,
}

/// Merge discovered workspaces and sessions from OpenCode, Codex, and DSH by canonical local path.
pub fn group_discovered_sessions(
    workspaces: &[DiscoveredExternalWorkspace],
    sessions: Vec<DiscoveredExternalSession>,
) -> Vec<MergedWorkspaceGroup> {
    let mut ws_lookup: HashMap<(ImportSourceKind, String), &DiscoveredExternalWorkspace> =
        HashMap::new();
    for ws in workspaces {
        ws_lookup.insert((ws.provider, ws.external_workspace_id.clone()), ws);
    }

    let mut groups: HashMap<String, GroupAcc> = HashMap::new();

    for session in sessions {
        let ws_hint = session
            .external_workspace_id
            .as_ref()
            .and_then(|id| ws_lookup.get(&(session.provider, id.clone())).copied());

        let raw_path = session
            .workspace_path_hint
            .as_deref()
            .or_else(|| ws_hint.and_then(|w| w.path.as_deref()))
            .or(session.cwd.as_deref());
        let canonical_path = raw_path.and_then(normalize_path);

        let is_default = should_use_default_bucket(canonical_path.as_deref(), ws_hint);

        let group_key = if is_default {
            "default".to_owned()
        } else if let Some(ref path) = canonical_path {
            format!("path:{path}")
        } else if let Some(ref ws_id) = session.external_workspace_id {
            format!("ws:{}:{ws_id}", session.provider)
        } else {
            "default".to_owned()
        };

        let candidate_name = if is_default {
            Some("Defaults".to_owned())
        } else {
            ws_hint
                .map(|w| w.name.trim())
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .or_else(|| {
                    session
                        .workspace_name_hint
                        .as_deref()
                        .map(str::trim)
                        .filter(|n| !n.is_empty())
                        .map(str::to_owned)
                })
                .or_else(|| {
                    canonical_path
                        .as_deref()
                        .and_then(|p| {
                            PathBuf::from(p)
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                        })
                        .filter(|n| !n.is_empty())
                })
        };

        let entry = groups.entry(group_key.clone()).or_insert_with(|| GroupAcc {
            group_key,
            display_name: None,
            canonical_path: if is_default {
                None
            } else {
                canonical_path.clone()
            },
            is_default_bucket: is_default,
            providers: BTreeSet::new(),
            sessions: Vec::new(),
        });

        if entry.display_name.is_none() {
            entry.display_name = candidate_name;
        }
        entry.providers.insert(session.provider);
        entry.sessions.push(session);
    }

    let mut result: Vec<MergedWorkspaceGroup> = groups
        .into_values()
        .map(|mut acc| {
            acc.sessions.sort_by(|a, b| {
                b.updated_at_ms
                    .cmp(&a.updated_at_ms)
                    .then_with(|| a.external_session_id.cmp(&b.external_session_id))
            });
            let display_name = acc.display_name.unwrap_or_else(|| {
                if acc.is_default_bucket {
                    "Defaults".to_owned()
                } else {
                    acc.canonical_path
                        .clone()
                        .unwrap_or_else(|| "Workspace".to_owned())
                }
            });
            MergedWorkspaceGroup {
                group_key: acc.group_key,
                display_name,
                canonical_path: acc.canonical_path,
                is_default_bucket: acc.is_default_bucket,
                providers: acc.providers.into_iter().collect(),
                sessions: acc.sessions,
            }
        })
        .collect();

    result.sort_by(|a, b| {
        a.is_default_bucket
            .cmp(&b.is_default_bucket)
            .then_with(|| {
                let a_latest = a.sessions.first().map(|s| s.updated_at_ms).unwrap_or(0);
                let b_latest = b.sessions.first().map(|s| s.updated_at_ms).unwrap_or(0);
                b_latest.cmp(&a_latest)
            })
            .then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
    });

    result
}
