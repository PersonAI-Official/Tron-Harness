//! Content-addressed deduplicated storage for `tron.context-view` snapshot payloads.
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io::{Read, Write},
};

use eliteforge_agent_core as fw;
use eliteforge_agent_official_plugin_storage_local::SqliteDatabase;
use flate2::{Compression, read::ZlibDecoder, write::ZlibEncoder};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::domain::{
    agent::{AgentMessage, AgentMessagePart, AgentRunContext, EffectiveTool},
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
            AgentMessagePart::Image { data, .. } => {
                if !fw::MediaSource::is_public_url_str(data) {
                    *data = "[omitted]".into();
                }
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

/// Persist any unseen blobs and the lightweight `tron.context-view` reference event in one SQLite transaction.
pub(super) async fn persist_snapshot(
    db: &SqliteDatabase,
    sessions: &dyn fw::SessionLifecycleStore,
    session: &str,
    context: &AgentRunContext,
    snapshot: PreparedContextSnapshot,
) -> Result<u64, fw::StateError> {
    let mut event = fw::SessionEvent::new(session, "tron.context-view", snapshot.payload);
    event.run_id = fw::RunId::parse_str(&context.run_code).ok();
    let blobs = snapshot.blobs;
    let session_id = session.to_owned();
    let created_at = chrono::Utc::now().timestamp_millis();
    db.transaction(async move {
        if !blobs.is_empty() {
            let hashes_json = serde_json::to_string(
                &blobs
                    .iter()
                    .map(|blob| blob.content_hash.as_str())
                    .collect::<Vec<_>>(),
            )
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
            db.call(move |connection| -> rusqlite::Result<()> {
                let existing: HashSet<String> = {
                    let mut query = connection.prepare_cached(
                        "SELECT content_hash FROM context_snapshot_blobs WHERE session_code=?1 AND content_hash IN (SELECT value FROM json_each(?2))",
                    )?;
                    query
                        .query_map(rusqlite::params![&session_id, &hashes_json], |row| {
                            row.get(0)
                        })?
                        .collect::<rusqlite::Result<HashSet<_>>>()?
                };
                if existing.len() < blobs.len() {
                    let mut insert = connection.prepare_cached(
                        "INSERT OR IGNORE INTO context_snapshot_blobs (session_code, content_hash, kind, encoding, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    )?;
                    for blob in blobs {
                        if !existing.contains(&blob.content_hash) {
                            insert.execute(rusqlite::params![
                                &session_id,
                                blob.content_hash,
                                blob.kind,
                                blob.encoding,
                                blob.payload,
                                created_at,
                            ])?;
                        }
                    }
                }
                Ok(())
            })
            .await
            .map_err(|error| fw::StateError::Backend(error.to_string()))?;
        }
        let stored = sessions.append_event(event).await?;
        Ok(stored.sequence)
    })
    .await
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
    let hashes_json =
        serde_json::to_string(&unique).map_err(|_| ShortTermMemoryError::StorageFailure)?;
    let session = session_code.to_owned();
    let rows = db
        .call_read(
            move |connection| -> rusqlite::Result<Vec<(String, String, Vec<u8>)>> {
                let mut query = connection.prepare_cached(
                    "SELECT content_hash, encoding, payload FROM context_snapshot_blobs WHERE session_code=?1 AND content_hash IN (SELECT value FROM json_each(?2))",
                )?;
                query
                    .query_map(rusqlite::params![&session, &hashes_json], |row| {
                        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                    })?
                    .collect()
            },
        )
        .await
        .map_err(|_| ShortTermMemoryError::StorageFailure)?;
    let mut by_hash = HashMap::with_capacity(rows.len());
    for (hash, encoding, payload) in rows {
        by_hash.insert(hash, decode_blob_value(&encoding, &payload)?);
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
