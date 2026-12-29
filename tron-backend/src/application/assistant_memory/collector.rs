//! Reads durable Framework history with product-owned provenance, never process logs.
use crate::{application::agent::FrameworkHost, domain::assistant_memory::*};
use rusqlite::params;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Most sessions bound by one batched history read; longer lists are split.
const SESSION_CHUNK: usize = 500;

#[derive(Clone)]
pub struct AssistantMemorySourceCollector {
    host: FrameworkHost,
}
impl AssistantMemorySourceCollector {
    pub fn new(host: FrameworkHost) -> Self {
        Self { host }
    }
    pub async fn collect(
        &self,
        user: &str,
        memory_assistant: &str,
    ) -> Result<Vec<MemorySource>, AssistantMemoryError> {
        self.collect_incremental(user, memory_assistant, &BTreeMap::new())
            .await
    }
    pub async fn collect_incremental(
        &self,
        user: &str,
        memory_assistant: &str,
        cursors: &BTreeMap<String, String>,
    ) -> Result<Vec<MemorySource>, AssistantMemoryError> {
        let database = self
            .host
            .shared_database()
            .await
            .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
        let profile_user = user.to_owned();
        let user = user.to_owned();
        // (workspace, root owner assistant, lineage, agent) of every session the
        // user owns: chat links, collaboration threads and assistant sessions.
        let mut links=database.call(move|c| {
            let mut sessions=BTreeMap::<String,(String,Option<String>,Vec<String>,Option<String>)>::new();
            let mut query=c.prepare("SELECT session_id,workspace_code,user_code,agent_code FROM workspace_session_links")?;
            for row in query.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?)))? {
                let(id,workspace,user_code,agent_code)=row?;
                // Links are trusted persisted host state, not model-provided task arguments.
                if user_code.as_deref()!=Some(user.as_str()) { continue; }
                sessions.insert(id,(workspace,None,Vec::new(),agent_code));
            }
            let mut query=c.prepare("SELECT session_id,workspace_code,owner_kind,owner_code,record_json FROM collaboration_threads WHERE user_code=?1")?;
            for row in query.query_map([&user],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?)))? {
                let(id,workspace,kind,owner,json)=row?;let value:Value=serde_json::from_str(&json).unwrap_or(Value::Null);
                let lineage=value["lineageAssistantCodes"].as_array().map(|a|a.iter().filter_map(|v|v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
                let owner_opt=(kind.eq_ignore_ascii_case("ASSISTANT")).then_some(owner);
                let agent_code=value["agentCode"].as_str().or_else(||value["agent_code"].as_str()).map(str::to_owned).or_else(||owner_opt.clone());
                sessions.insert(id,(workspace,owner_opt,lineage,agent_code));
            }
            let mut query=c.prepare("SELECT session_code,assistant_code,record_json FROM assistant_sessions")?;
            for row in query.query_map([],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?)))? {
                let(id,owner,json)=row?;let value:Value=serde_json::from_str(&json).unwrap_or(Value::Null);
                // Platform sessions have no workspace; user-scoped facts still use the current profile.
                if value["userCode"].as_str()!=Some(user.as_str()) && !sessions.contains_key(&id) { continue; }
                let workspace=value["workspaceCode"].as_str().unwrap_or("").to_owned();
                sessions.insert(id,(workspace,Some(owner.clone()),Vec::new(),Some(owner)));
            }
            Ok::<_,rusqlite::Error>(sessions)
        }).await.map_err(|e|AssistantMemoryError::Storage(e.to_string()))?;
        let framework = self
            .host
            .storage_framework()
            .await
            .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
        // Read the trusted child-session index once; do not fetch unused run details.
        let roots = links
            .iter()
            .filter(|(_, (_, owner, lineage, _))| {
                owner.as_deref() != Some(memory_assistant)
                    && !lineage.iter().any(|code| code == memory_assistant)
            })
            .map(|(root, _)| root.clone())
            .collect::<Vec<_>>();
        let children = framework
            .sessions()
            .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?
            .read_contexts(&roots, "tron.subagents")
            .await
            .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
        for (root, context) in roots.into_iter().zip(children) {
            // The index is a JSON array; older rows stored the same array as a
            // JSON string. Accept both so no lineage is silently skipped.
            let Some((_, value)) = context else {
                continue;
            };
            let records: Vec<crate::application::agent::SubagentRecord> = match value {
                Value::String(raw) => serde_json::from_str(&raw),
                value => serde_json::from_value(value),
            }
            .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
            let Some((workspace, owner, lineage, _)) = links.get(&root).cloned() else {
                continue;
            };
            for child in records
                .into_iter()
                .filter(|record| record.user_code.as_deref() == Some(&profile_user))
            {
                let child_agent = (!child.agent_code.trim().is_empty()).then_some(child.agent_code);
                links.entry(child.session_id).or_insert_with(|| {
                    (
                        workspace.clone(),
                        owner.clone(),
                        lineage.clone(),
                        child_agent,
                    )
                });
            }
        }
        let history = framework
            .history()
            .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
        // One batched history revision read decides whether a scan can be
        // skipped; the result keeps the input order, "0" for a missing session.
        let sessions: Vec<String> = links.keys().cloned().collect();
        let mut versions = BTreeMap::new();
        for chunk in sessions.chunks(SESSION_CHUNK) {
            let revisions = history
                .context_revisions(chunk)
                .await
                .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
            versions.extend(chunk.iter().cloned().zip(revisions));
        }
        let mut sources = Vec::new();
        let mut completed_versions = BTreeMap::new();
        for (session, (workspace, owner, lineage, agent_code)) in links {
            if owner.as_deref() == Some(memory_assistant)
                || lineage.iter().any(|code| code == memory_assistant)
            {
                continue;
            }
            let progress_key = format!("history-v1:{session}");
            let stamp = |version: &str| {
                serde_json::to_string(&(version, &workspace, &owner, &lineage))
                    .map_err(|e| AssistantMemoryError::Storage(e.to_string()))
            };
            let version = versions.get(&session).map(String::as_str).unwrap_or("0");
            if cursors.get(&progress_key) == Some(&stamp(version)?) {
                continue;
            }
            let mut cursor = None;
            let mut fully_processed = true;
            loop {
                let page = history
                    .read_session(
                        &session,
                        eliteforge_agent_core::HistoryQuery {
                            limit: 100,
                            cursor: cursor.take(),
                        },
                    )
                    .await
                    .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
                for message in &page.records.messages {
                    if message.status != eliteforge_agent_core::HistoryStatus::Completed {
                        continue;
                    }
                    let text = message
                        .content
                        .iter()
                        .filter_map(|block| match block {
                            eliteforge_agent_core::HistoryContentBlock::Text { text } => {
                                Some(text.as_str())
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.trim().is_empty() {
                        fully_processed &= append_chunks(
                            &mut sources,
                            ChunkAppend {
                                session: &session,
                                record: &message.id,
                                workspace: &workspace,
                                owner: &owner,
                                lineage: &lineage,
                                agent_code: &agent_code,
                                kind: if message.role == eliteforge_agent_core::Role::User {
                                    MemorySourceKind::UserStatement
                                } else {
                                    MemorySourceKind::Conversation
                                },
                                text: &format!(
                                    "{} {:?}: {}",
                                    message.created_at_ms, message.role, text
                                ),
                            },
                            cursors,
                        );
                        if sources.len() >= 64
                            || sources.iter().map(|s| s.excerpt.len()).sum::<usize>() >= 112 * 1024
                        {
                            return Ok(sources);
                        }
                    }
                }
                for tool in &page.records.tool_invocations {
                    if tool.tool_name.starts_with("memory_")
                        || tool.tool_name.starts_with("assistant_")
                    {
                        continue;
                    }
                    if tool.status == eliteforge_agent_core::HistoryStatus::Completed
                        && tool.is_error != Some(true)
                    {
                        let json = serde_json::to_string(tool)
                            .map_err(|e| AssistantMemoryError::Storage(e.to_string()))?;
                        fully_processed &= append_chunks(
                            &mut sources,
                            ChunkAppend {
                                session: &session,
                                record: &tool.id.to_string(),
                                workspace: &workspace,
                                owner: &owner,
                                lineage: &lineage,
                                agent_code: &agent_code,
                                kind: MemorySourceKind::TaskResult,
                                text: &format!("Verified successful tool outcome: {json}"),
                            },
                            cursors,
                        );
                        if sources.len() >= 64
                            || sources.iter().map(|s| s.excerpt.len()).sum::<usize>() >= 112 * 1024
                        {
                            return Ok(sources);
                        }
                    }
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    if fully_processed {
                        // Only acknowledge a fully scanned version whose chunks
                        // are already committed. Pending/failed batches cannot
                        // advance this gate. A concurrent write changes version
                        // and makes the next collection read it again.
                        completed_versions.insert(progress_key.clone(), stamp(version)?);
                    }
                    break;
                }
            }
        }
        if !completed_versions.is_empty() {
            let assistant = memory_assistant.to_owned();
            database.call(move |c| {
                let mut statement = c.prepare("INSERT INTO assistant_memory_cursors(user_code,assistant_code,source_key,source_version) VALUES (?1,?2,?3,?4) ON CONFLICT(user_code,assistant_code,source_key) DO UPDATE SET source_version=excluded.source_version")?;
                for (key, value) in &completed_versions {
                    statement.execute(params![profile_user, assistant, key, value])?;
                }
                Ok::<_,rusqlite::Error>(())
            }).await.map_err(|e|AssistantMemoryError::Storage(e.to_string()))?;
        }
        Ok(sources)
    }
}

struct ChunkAppend<'a> {
    session: &'a str,
    record: &'a str,
    workspace: &'a str,
    owner: &'a Option<String>,
    lineage: &'a [String],
    agent_code: &'a Option<String>,
    kind: MemorySourceKind,
    text: &'a str,
}

fn append_chunks(
    sources: &mut Vec<MemorySource>,
    chunk: ChunkAppend<'_>,
    cursors: &BTreeMap<String, String>,
) -> bool {
    let ChunkAppend {
        session,
        record,
        workspace,
        owner,
        lineage,
        agent_code,
        kind,
        text,
    } = chunk;
    let mut processed = true;
    let chars: Vec<_> = text.chars().collect();
    for (index, chunk) in chars.chunks(8192).enumerate() {
        let excerpt: String = chunk.iter().collect();
        let source = MemorySource {
            source_code: format!("{session}/{record}/{index}"),
            workspace_code: workspace.into(),
            version: hex::encode(Sha256::digest(excerpt.as_bytes())),
            excerpt,
            root_owner_assistant_code: owner.clone(),
            lineage_assistant_codes: lineage.to_vec(),
            agent_code: agent_code.clone(),
            kind,
        };
        if cursors.get(&source.identity()) == Some(&source.version) {
            continue;
        }
        processed = false;
        if sources.len() >= 64
            || sources.iter().map(|s| s.excerpt.len()).sum::<usize>() + source.excerpt.len()
                > 128 * 1024
        {
            return false;
        }
        sources.push(source);
    }
    processed
}
