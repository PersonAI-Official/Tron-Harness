//! Bounded per-session context snapshots (`context_snapshots`) whose message
//! and tool payloads are content-addressed through `context_snapshot_blobs`.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Read, Write},
};

use eliteforge_agent_core as fw;
use crate::adapters::outbound::persistence::sqlite::in_lists::InList;
use eliteforge_agent_official_plugin_storage_local::SqliteDatabase;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::domain::{
    agent::{AgentMessage, AgentMessagePart, EffectiveTool},
    short_term_memory::ShortTermMemoryError,
};

pub(super) const SNAPSHOT_FORMAT_VERSION: u64 = 2;
const BLOB_COMPRESSION_THRESHOLD_BYTES: usize = 1024;

pub(super) struct PreparedContextSnapshot {
    pub(super) payload: Value,
    blobs: Vec<PreparedBlob>,
}

struct PreparedBlob {
    content_hash: String,
    kind: &'static str,
    encoding: &'static str,
    payload: Vec<u8>,
}

/// Serialize and deduplicate messages and tool schemas outside any SQLite write lock.
pub(super) fn prepare_snapshot(
    messages: &[AgentMessage],
    tools: &[EffectiveTool],
    budget_breakdown: &Value,
    report: &fw::ContextAssemblyReport,
    execution_scope: &crate::domain::agent::AgentExecutionScope,
) -> Result<PreparedContextSnapshot, ShortTermMemoryError> {
    let mut unique_blobs = BTreeMap::<String, PreparedBlob>::new();
    let mut message_refs = Vec::with_capacity(messages.len());
    for message in messages {
        let sanitized = sanitize_snapshot_message(message);
        let hash = collect_blob("message", &sanitized, &mut unique_blobs)?;
        message_refs.push(hash);
    }
    let mut tool_refs = Vec::with_capacity(tools.len());
    for tool in tools {
        let hash = collect_blob("tool", tool, &mut unique_blobs)?;
        tool_refs.push(hash);
    }
    let payload = json!({
        "formatVersion": SNAPSHOT_FORMAT_VERSION,
        "messageRefs": message_refs,
        "toolRefs": tool_refs,
        "budgetBreakdown": budget_breakdown,
        "contextReport": report,
        "executionScope": execution_scope,
    });
    Ok(PreparedContextSnapshot {
        payload,
        blobs: unique_blobs.into_values().collect(),
    })
}

fn json_has_media_blocks(value: &Value) -> bool {
    match value {
        Value::Array(items) => items.iter().any(json_has_media_blocks),
        Value::Object(map) => {
            map.get("type").and_then(Value::as_str) == Some("media")
                || map.values().any(json_has_media_blocks)
        }
        _ => false,
    }
}

fn sanitize_snapshot_message(message: &AgentMessage) -> AgentMessage {
    let mut cloned = message.clone();
    for part in &mut cloned.parts {
        match part {
            AgentMessagePart::Image { data, .. }
                if !fw::MediaSource::is_public_url_str(data)
                    && !data.starts_with("local-media:")
                    && !data.starts_with("artifact:") =>
            {
                *data = "[omitted]".into();
            }
            AgentMessagePart::ToolResult {
                metadata: Some(meta),
                ..
            } => {
                if let Some(native_content) = meta.get_mut("frameworkNativeContent")
                    && json_has_media_blocks(native_content)
                    && let Ok(content) =
                        serde_json::from_value::<fw::Content>(native_content.clone())
                    && let Ok(sanitized) = serde_json::to_value(content.for_presentation())
                {
                    *native_content = sanitized;
                }
                if let Some(native_result) = meta.get_mut("frameworkNativeResult")
                    && json_has_media_blocks(native_result)
                    && let Ok(Some(mut tr)) = serde_json::from_value::<Option<fw::ToolResultMetadata>>(
                        native_result.clone(),
                    )
                    && let Some(structured) = tr.structured.take()
                {
                    tr.structured = fw::ToolOutput {
                        structured: Some(structured),
                        ..fw::ToolOutput::default()
                    }
                    .for_presentation()
                    .structured;
                    if let Ok(sanitized) = serde_json::to_value(Some(tr)) {
                        *native_result = sanitized;
                    }
                }
            }
            _ => {}
        }
    }
    cloned
}

fn collect_blob(
    kind: &'static str,
    item: &impl Serialize,
    unique_blobs: &mut BTreeMap<String, PreparedBlob>,
) -> Result<String, ShortTermMemoryError> {
    let raw = serde_json::to_vec(item).map_err(|_| ShortTermMemoryError::StorageFailure)?;
    let mut hasher = Sha256::new();
    hasher.update(kind.as_bytes());
    hasher.update(b"\0");
    hasher.update(&raw);
    let content_hash = hex::encode(hasher.finalize());
    if !unique_blobs.contains_key(&content_hash) {
        let (encoding, payload) = encode_blob_bytes(raw);
        unique_blobs.insert(
            content_hash.clone(),
            PreparedBlob {
                content_hash: content_hash.clone(),
                kind,
                encoding,
                payload,
            },
        );
    }
    Ok(content_hash)
}

fn encode_blob_bytes(raw: Vec<u8>) -> (&'static str, Vec<u8>) {
    if raw.len() > BLOB_COMPRESSION_THRESHOLD_BYTES {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
        if encoder.write_all(&raw).is_ok()
            && let Ok(compressed) = encoder.finish()
            && compressed.len() < raw.len()
        {
            return ("zlib", compressed);
        }
    }
    ("identity", raw)
}

fn decode_blob_value(encoding: &str, payload: &[u8]) -> Result<Value, ShortTermMemoryError> {
    match encoding {
        "identity" => serde_json::from_slice(payload),
        "zlib" => {
            let mut decoder = ZlibDecoder::new(payload);
            let mut decoded = Vec::new();
            decoder
                .read_to_end(&mut decoded)
                .map_err(|_| ShortTermMemoryError::StorageFailure)?;
            serde_json::from_slice(&decoded)
        }
        _ => return Err(ShortTermMemoryError::StorageFailure),
    }
    .map_err(|_| ShortTermMemoryError::StorageFailure)
}

/// Most recent context snapshots kept per session; older rows are pruned in
/// the same transaction that writes a new one.
pub(crate) const MAX_SESSION_SNAPSHOTS: usize = 20;

/// Most parameters bound by one statement. The session takes one, so an `IN`
/// list next to it holds at most one less; longer lists are split.
const MAX_BOUND_PARAMS: usize = 500;
const LIST_CHUNK: usize = MAX_BOUND_PARAMS - 1;

/// One stored context snapshot: its per-session sequence, the assembled
/// payload and the token budget breakdown recorded next to it.
pub(crate) struct ContextSnapshot {
    pub sequence: u64,
    pub payload: Value,
    pub budget_breakdown: Value,
}

/// Context snapshots of specific runs, for matching maintenance windows.
pub(crate) struct RunSnapshot {
    pub run_id: String,
    pub created_at_ms: i64,
    pub payload: Value,
}

/// Persist any unseen blobs and the lightweight snapshot row, then prune the
/// session to [`MAX_SESSION_SNAPSHOTS`], all in one transaction. The session's
/// deleted-run set is embedded so a later history edit invalidates the
/// snapshot. Returns the snapshot's sequence (its creation time in ms).
pub(super) async fn persist_snapshot(
    db: &SqliteDatabase,
    session: &str,
    run_code: Option<&str>,
    snapshot: PreparedContextSnapshot,
    deleted_runs: &[fw::RunId],
) -> Result<u64, fw::StateError> {
    let mut payload = snapshot.payload;
    if let Some(object) = payload.as_object_mut() {
        object.insert(
            "deletedRuns".into(),
            Value::Array(deleted_runs.iter().map(|id| Value::String(id.to_string())).collect()),
        );
    }
    let payload_json =
        serde_json::to_string(&payload).map_err(|error| fw::StateError::Backend(error.to_string()))?;
    let budget_breakdown_json = serde_json::to_string(&payload["budgetBreakdown"])
        .map_err(|error| fw::StateError::Backend(error.to_string()))?;
    let blobs = snapshot.blobs;
    let session_id = session.to_owned();
    let blobs_session = session_id.clone();
    let run_id = run_code.map(str::to_owned);
    let created_at = chrono::Utc::now().timestamp_millis();
    let kept = MAX_SESSION_SNAPSHOTS as i64;
    let sequence = db
        .transaction(async move {
            // Unseen blobs only. The lookup is split into bounded `IN` lists
            // and prepared afresh, so statements of varying shape never fill
            // the connection's statement cache.
            let mut existing: HashSet<String> = HashSet::new();
            for chunk in blobs.chunks(LIST_CHUNK) {
                let hashes: Vec<String> = chunk
                    .iter()
                    .map(|blob| blob.content_hash.clone())
                    .collect();
                let read_session = blobs_session.clone();
                let found = db
                    .call_read(move |connection| -> rusqlite::Result<Vec<String>> {
                        let selected = InList::new(2, hashes.iter().map(String::as_str));
                        let mut query = connection.prepare(&format!(
                            "SELECT content_hash FROM context_snapshot_blobs WHERE session_code=?1 AND content_hash IN ({})",
                            selected.placeholders()
                        ))?;
                        let parameters = std::iter::once(rusqlite::types::Value::Text(
                            read_session,
                        ))
                        .chain(selected.into_values());
                        query
                            .query_map(rusqlite::params_from_iter(parameters), |row| {
                                row.get(0)
                            })?
                            .collect()
                    })
                    .await
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?;
                existing.extend(found);
            }
            if existing.len() < blobs.len() {
                db.call(move |connection| -> rusqlite::Result<()> {
                    let mut insert = connection.prepare(
                        "INSERT INTO context_snapshot_blobs (session_code, content_hash, kind, encoding, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(session_code, content_hash) DO NOTHING",
                    )?;
                    for blob in blobs {
                        if !existing.contains(&blob.content_hash) {
                            insert.execute(rusqlite::params![
                                &blobs_session,
                                blob.content_hash,
                                blob.kind,
                                blob.encoding,
                                blob.payload,
                                created_at,
                            ])?;
                        }
                    }
                    Ok(())
                })
                .await
                .map_err(|error| fw::StateError::Backend(error.to_string()))?;
            }
            let sequence = db
                .call(move |connection| -> rusqlite::Result<i64> {
                    // Strictly increasing per session, so a sequence identifies one row.
                    let latest: i64 = connection.query_row(
                        "SELECT COALESCE(MAX(created_at_ms), 0) FROM context_snapshots WHERE session_id=?1",
                        [&session_id],
                        |row| row.get(0),
                    )?;
                    let sequence = created_at.max(latest.saturating_add(1));
                    connection.execute(
                        "INSERT INTO context_snapshots(id, session_id, run_id, step_id, budget_breakdown_json, payload_json, created_at_ms) VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6)",
                        rusqlite::params![fw::RunId::new_v4().to_string(), session_id, run_id, budget_breakdown_json, payload_json, sequence],
                    )?;
                    // Prune the session to its newest snapshots, then the
                    // blobs none of them references, in this same transaction.
                    connection.execute(
                        "DELETE FROM context_snapshots WHERE session_id=?1 AND id NOT IN (SELECT id FROM context_snapshots WHERE session_id=?1 ORDER BY created_at_ms DESC LIMIT ?2)",
                        rusqlite::params![session_id, kept],
                    )?;
                    prune_orphan_blobs(connection, &session_id)?;
                    Ok(sequence)
                })
                .await
                .map_err(|error| fw::StateError::Backend(error.to_string()))?;
            Ok(sequence as u64)
        })
        .await?;
    Ok(sequence)
}

/// The blob hashes a snapshot payload references (`messageRefs`, `toolRefs`).
/// `None` when the payload cannot be read. Format v1 payloads inline their
/// content and reference no blobs.
fn snapshot_blob_refs(payload: &str) -> Option<Vec<String>> {
    let value: Value = serde_json::from_str(payload).ok()?;
    let mut refs = Vec::new();
    for key in ["messageRefs", "toolRefs"] {
        match value.get(key) {
            None => {}
            Some(Value::Array(items)) => {
                for item in items {
                    refs.push(item.as_str()?.to_owned());
                }
            }
            Some(_) => return None,
        }
    }
    Some(refs)
}

/// Delete the blobs of `session` that none of its snapshots reference and
/// return how many were removed. Snapshot payloads embed the hashes, so the
/// live set is collected in Rust; an unreadable payload keeps every blob,
/// since a missing blob would make that snapshot unreadable.
fn prune_orphan_blobs(connection: &rusqlite::Connection, session: &str) -> rusqlite::Result<usize> {
    let payloads: Vec<String> = {
        let mut query =
            connection.prepare("SELECT payload_json FROM context_snapshots WHERE session_id=?1")?;
        query
            .query_map([session], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let mut referenced: HashSet<String> = HashSet::new();
    for payload in &payloads {
        let Some(refs) = snapshot_blob_refs(payload) else {
            return Ok(0);
        };
        referenced.extend(refs);
    }
    let stored: Vec<String> = {
        let mut query = connection
            .prepare("SELECT content_hash FROM context_snapshot_blobs WHERE session_code=?1")?;
        query
            .query_map([session], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let orphans: Vec<&String> = stored
        .iter()
        .filter(|hash| !referenced.contains(*hash))
        .collect();
    let mut removed = 0;
    for chunk in orphans.chunks(LIST_CHUNK) {
        let selected = InList::new(2, chunk.iter().map(|hash| hash.as_str()));
        let placeholders = selected.placeholders().to_owned();
        let parameters = std::iter::once(rusqlite::types::Value::Text(session.to_owned()))
            .chain(selected.into_values());
        removed += connection.execute(
            &format!(
                "DELETE FROM context_snapshot_blobs WHERE session_code=?1 AND content_hash IN ({placeholders})",
            ),
            rusqlite::params_from_iter(parameters),
        )?;
    }
    Ok(removed)
}

/// Reclaim orphan blobs of every session, each in its own write transaction.
/// Returns the number of blobs removed.
pub(crate) async fn sweep_snapshot_blobs(db: &SqliteDatabase) -> Result<usize, fw::StateError> {
    let sessions: Vec<String> = db
        .call_read(move |connection| -> rusqlite::Result<Vec<String>> {
            let mut query =
                connection.prepare("SELECT DISTINCT session_code FROM context_snapshot_blobs")?;
            query
                .query_map([], |row| row.get::<_, String>(0))?
                .collect()
        })
        .await
        .map_err(|error| fw::StateError::Backend(error.to_string()))?;
    let mut removed = 0;
    for session in sessions {
        removed += db
            .call(move |connection| prune_orphan_blobs(connection, &session))
            .await
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
    }
    Ok(removed)
}

fn read_snapshot(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, String, String)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

fn parse_snapshot(row: Option<(i64, String, String)>) -> Result<Option<ContextSnapshot>, fw::StateError> {
    row.map(|(sequence, payload_json, budget_json)| {
        Ok(ContextSnapshot {
            sequence: u64::try_from(sequence).map_err(|_| fw::StateError::Backend("snapshot sequence is invalid".into()))?,
            payload: serde_json::from_str(&payload_json).map_err(|error| fw::StateError::Backend(error.to_string()))?,
            budget_breakdown: serde_json::from_str(&budget_json).unwrap_or(Value::Null),
        })
    })
    .transpose()
}

/// The newest snapshot of a session, if any.
pub(crate) async fn latest_snapshot(
    db: &SqliteDatabase,
    session: &str,
) -> Result<Option<ContextSnapshot>, fw::StateError> {
    let session = session.to_owned();
    parse_snapshot(
        db.call_read(move |connection| {
            connection
                .query_row(
                    "SELECT created_at_ms, payload_json, budget_breakdown_json FROM context_snapshots WHERE session_id=?1 ORDER BY created_at_ms DESC LIMIT 1",
                    [session],
                    read_snapshot,
                )
                .optional()
        })
        .await
        .map_err(|error| fw::StateError::Backend(error.to_string()))?,
    )
}

/// The newest snapshot of a session recorded at or before `sequence`.
pub(crate) async fn snapshot_at_sequence(
    db: &SqliteDatabase,
    session: &str,
    sequence: u64,
) -> Result<Option<ContextSnapshot>, fw::StateError> {
    let session = session.to_owned();
    let before = i64::try_from(sequence).unwrap_or(i64::MAX);
    parse_snapshot(
        db.call_read(move |connection| {
            connection
                .query_row(
                    "SELECT created_at_ms, payload_json, budget_breakdown_json FROM context_snapshots WHERE session_id=?1 AND created_at_ms<=?2 ORDER BY created_at_ms DESC LIMIT 1",
                    params![session, before],
                    read_snapshot,
                )
                .optional()
        })
        .await
        .map_err(|error| fw::StateError::Backend(error.to_string()))?,
    )
}

/// Every retained snapshot of the given runs, oldest first. The runs are
/// looked up in bounded `IN` lists and merged by creation time.
pub(crate) async fn run_snapshots(
    db: &SqliteDatabase,
    session: &str,
    run_ids: &[String],
) -> Result<Vec<RunSnapshot>, fw::StateError> {
    let mut rows: Vec<(String, i64, String)> = Vec::new();
    for chunk in run_ids.chunks(LIST_CHUNK) {
        let selected = InList::new(2, chunk.iter().map(String::as_str));
        let sql = format!(
            "SELECT run_id, created_at_ms, payload_json FROM context_snapshots WHERE session_id=?1 AND run_id IN ({}) ORDER BY created_at_ms",
            selected.placeholders()
        );
        let parameters = std::iter::once(rusqlite::types::Value::Text(session.to_owned()))
            .chain(selected.into_values())
            .collect::<Vec<_>>();
        let found = db
            .call_read(move |connection| {
                connection
                    .prepare(&sql)?
                    .query_map(rusqlite::params_from_iter(parameters), |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, i64>(1)?,
                            row.get::<_, String>(2)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
        rows.extend(found);
    }
    rows.sort_by_key(|(_, created_at_ms, _)| *created_at_ms);
    rows.into_iter()
        .map(|(run_id, created_at_ms, payload_json)| {
            Ok(RunSnapshot {
                run_id,
                created_at_ms,
                payload: serde_json::from_str(&payload_json)
                    .map_err(|error| fw::StateError::Backend(error.to_string()))?,
            })
        })
        .collect()
}

/// Deleted-run identities recorded in a snapshot when it was taken.
pub(crate) fn snapshot_deleted_runs(snapshot: &ContextSnapshot) -> Vec<String> {
    snapshot
        .payload["deletedRuns"]
        .as_array()
        .map(|runs| runs.iter().filter_map(|run| run.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

/// Fetch only the requested hashes for `session_code` and reconstruct them in the exact order of `refs`.
pub(super) async fn load_ordered_values(
    db: &SqliteDatabase,
    session_code: &str,
    refs: &[&str],
) -> Result<Vec<Value>, ShortTermMemoryError> {
    if refs.is_empty() {
        return Ok(Vec::new());
    }
    let unique: Vec<String> = refs
        .iter()
        .copied()
        .collect::<HashSet<_>>()
        .into_iter()
        .map(str::to_owned)
        .collect();
    // The lookup is split into bounded `IN` lists and prepared afresh: their
    // count varies with every snapshot, so caching would only thrash.
    let mut by_hash = HashMap::new();
    for chunk in unique.chunks(LIST_CHUNK) {
        let selected = InList::new(2, chunk.iter().map(String::as_str));
        let sql = format!(
            "SELECT content_hash, encoding, payload FROM context_snapshot_blobs WHERE session_code=?1 AND content_hash IN ({})",
            selected.placeholders()
        );
        let parameters = std::iter::once(rusqlite::types::Value::Text(session_code.to_owned()))
            .chain(selected.into_values())
            .collect::<Vec<_>>();
        let rows = db
            .call_read(
                move |connection| -> rusqlite::Result<Vec<(String, String, Vec<u8>)>> {
                    let mut query = connection.prepare(&sql)?;
                    query
                        .query_map(rusqlite::params_from_iter(parameters), |row| {
                            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                        })?
                        .collect()
                },
            )
            .await
            .map_err(|_| ShortTermMemoryError::StorageFailure)?;
        for (hash, encoding, payload) in rows {
            by_hash.insert(hash, decode_blob_value(&encoding, &payload)?);
        }
    }
    let mut ordered = Vec::with_capacity(refs.len());
    for hash in refs {
        let value = by_hash
            .get(*hash)
            .ok_or(ShortTermMemoryError::StorageFailure)?
            .clone();
        ordered.push(value);
    }
    Ok(ordered)
}
