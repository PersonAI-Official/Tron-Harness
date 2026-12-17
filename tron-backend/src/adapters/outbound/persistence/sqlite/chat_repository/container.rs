//! Container mutations share the Framework transaction and reject a stale scope.
use super::*;

impl SqliteChatRepository {
    pub(super) async fn read_container_snapshot(
        &self,
        container: &ChatContainer,
    ) -> Result<ChatContainerSnapshot, ChatError> {
        self.framework().await?;
        let db = self.host.shared_database().await.map_err(chat_error)?;
        let container = container.clone();
        db.call(move |c| -> rusqlite::Result<ChatContainerSnapshot> {
            let (workspace, project, directory_codes) = match &container {
                ChatContainer::Project { workspace_code, project_code } => {
                    c.query_row("SELECT project_code FROM projects WHERE project_code=?1 AND workspace_code=?2", params![project_code, workspace_code], |row| row.get::<_, String>(0))?;
                    (workspace_code, Some(project_code), Vec::new())
                }
                ChatContainer::Directory { workspace_code, directory_code } => {
                    let (host, root): (String, String) = c.query_row("SELECT execution_host,canonical_path FROM directories WHERE directory_code=?1 AND workspace_code=?2", params![directory_code, workspace_code], |row| Ok((row.get(0)?, row.get(1)?)))?;
                    let mut query = c.prepare("SELECT directory_code,canonical_path FROM directories WHERE workspace_code=?1 AND execution_host=?2 ORDER BY directory_code")?;
                    let rows = query.query_map(params![workspace_code, host], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
                    let codes = rows.into_iter().filter(|(_, path)| std::path::Path::new(path).starts_with(&root)).map(|(code, _)| code).collect::<Vec<_>>();
                    (workspace_code, None, codes)
                }
            };
            let mut query = c.prepare(&link_query("WHERE workspace_code=?1 ORDER BY session_id"))?;
            let links = query.query_map([workspace], link_row)?.collect::<Result<Vec<Link>, _>>()?;
            let mut session_codes = Vec::new();
            for link in links {
                let included = if let Some(project) = &project {
                    link.project_code.as_ref() == Some(project)
                } else {
                    link.directory_code.as_ref().is_some_and(|code| directory_codes.contains(code))
                };
                if included { session_codes.push(link.session_id); }
            }
            let mut query = c.prepare("SELECT session_code,attachment_code FROM resource_chat_session_attachments WHERE workspace_code=?1 ORDER BY session_code,attachment_code")?;
            let attachments = query.query_map([workspace], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
            let attachment_codes = attachments.into_iter().filter(|(session, _)| session_codes.binary_search(session).is_ok()).map(|(_, code)| code).collect();
            Ok(ChatContainerSnapshot { directory_codes, session_codes, attachment_codes })
        }).await.map_err(|_| ChatError::StorageFailure)
    }

    pub(super) async fn apply_container_mutation(
        &self,
        container: &ChatContainer,
        expected: &ChatContainerSnapshot,
        mutation: ContainerMutation,
    ) -> Result<(), ChatError> {
        let delete = mutation == ContainerMutation::DeleteContainer;
        let framework = self.framework().await?;
        let sessions = framework
            .sessions()
            .map_err(|_| ChatError::StorageFailure)?;
        let db = self.host.shared_database().await.map_err(chat_error)?;
        // Stage only session-owned directories. User project directories are preserved.
        let mut staged = None;
        let result = db.transaction(async {
            let actual = self.read_container_snapshot(container).await.map_err(|e| fw::StateError::Backend(e.to_string()))?;
            if &actual != expected { return Err(fw::StateError::Conflict); }
            let selected = actual.session_codes.clone();
            let records = sessions
                .store
                .get_sessions(&selected)
                .await
                .map_err(|e| fw::StateError::Backend(e.to_string()))?;
            if records.iter().any(Option::is_none) || records.len() != selected.len() { return Err(fw::StateError::Conflict); }
            let records: Vec<fw::SessionRecord> = records.into_iter().flatten().collect();
            let active = sessions
                .store
                .find_active_goal_sessions(&selected)
                .await
                .map_err(|e| fw::StateError::Backend(e.to_string()))?;
            let selected_for_read = selected.clone();
            let blocked: std::collections::BTreeSet<String> = if selected_for_read.is_empty() {
                Default::default()
            } else {
                db
                .call_read(move |connection| {
                    let list = InList::new(1, selected_for_read.iter().map(String::as_str));
                    let sql = format!(
                        "SELECT d.session_code FROM assistant_sessions d
                         WHERE d.session_code IN ({}) AND d.purpose='Heartbeat' AND (
                             EXISTS(SELECT 1 FROM assistant_events e WHERE (e.session_code=d.session_code OR e.event_id=d.correlation_key) AND (e.source!='Heartbeat' OR e.status IN ('Queued','Running','AwaitingInput')))
                             OR EXISTS(SELECT 1 FROM tasks t WHERE t.work_session_code=d.session_code)
                             OR EXISTS(SELECT 1 FROM collaboration_threads t WHERE t.session_id=d.session_code)
                             OR EXISTS(SELECT 1 FROM assistant_work_changes w WHERE w.session_code=d.session_code AND w.resolved_at IS NULL))",
                        list.placeholders()
                    );
                    let mut query = connection.prepare(&sql).map_err(state_error)?;
                    query
                        .query_map(list.params(), |row| row.get::<_, String>(0))
                        .map_err(state_error)?
                        .collect::<Result<std::collections::BTreeSet<_>, _>>()
                        .map_err(state_error)
                })
                .await
                .map_err(|e| fw::StateError::Backend(e.to_string()))?
            };
            let owners = records
                .iter()
                .map(|record| record.id.clone())
                .collect::<std::collections::BTreeSet<_>>();
            if owners.iter().any(|id| active.contains(id))
                || (delete && owners.iter().any(|id| blocked.contains(id)))
            {
                return Err(fw::StateError::Busy);
            }
            if delete {
                let owners = self
                    .links_by_codes(&selected)
                    .await
                    .map_err(|e| fw::StateError::Backend(e.to_string()))?
                    .into_iter()
                    .map(|link| (link.session_id, link.user_code))
                    .collect();
                staged = Some(self.host.stage_session_working_directories(owners).await.map_err(|error| {
                    tracing::error!(%error, "session directory cleanup staging failed");
                    fw::StateError::Backend("session_directory_cleanup_failed".into())
                })?);
            }
            for record in &records {
                if delete {
                    // Framework retains its own busy, tombstone and lifecycle fences.
                    sessions.delete(&record.id).await?;
                } else if record.status != fw::SessionStatus::Archived {
                    sessions.archive(&record.id).await?;
                }
            }
            if delete && !selected.is_empty() {
                db.call(move |c| -> rusqlite::Result<()> {
                    let list = InList::new(1, selected.iter().map(String::as_str));
                    let placeholders = list.placeholders();
                    c.execute(
                        &format!("DELETE FROM assistant_events WHERE source='Heartbeat' AND EXISTS(SELECT 1 FROM assistant_sessions s WHERE s.session_code IN ({placeholders}) AND s.purpose='Heartbeat' AND (assistant_events.session_code=s.session_code OR assistant_events.event_id=s.correlation_key))"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM assistant_sessions WHERE session_code IN ({placeholders}) AND purpose='Heartbeat'"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM resource_chat_session_attachments WHERE session_code IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM chat_session_auto_model_routes WHERE session_code IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM provider_model_run_snapshots WHERE session_code IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM context_snapshot_blobs WHERE session_code IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM context_snapshots WHERE session_id IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("UPDATE automation_execution_records SET session_code=NULL WHERE session_code IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("UPDATE task_execution_records SET session_code=NULL WHERE session_code IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM external_session_imports WHERE tron_session_code IN ({placeholders})"),
                        list.params(),
                    )?;
                    c.execute(
                        &format!("DELETE FROM workspace_session_links WHERE session_id IN ({placeholders})"),
                        list.params(),
                    )?;
                    Ok(())
                }).await.map_err(|e| fw::StateError::Backend(e.to_string()))?;
            }
            if mutation != ContainerMutation::ArchiveSessions {
                let container = container.clone();
                db.call(move |c| -> rusqlite::Result<()> {
                    let now = chrono::Utc::now().timestamp_millis();
                    match container {
                        ChatContainer::Project { workspace_code, project_code } => {
                            if delete {
                                // 旧外键 `topic_memos/topic_references.project_code → projects(project_code)
                                // ON DELETE CASCADE` 的显式实现：主题子表先于项目删除。
                                c.execute("DELETE FROM topic_references WHERE project_code=?1", [&project_code])?;
                                c.execute("DELETE FROM topic_memos WHERE project_code=?1", [&project_code])?;
                                c.execute("DELETE FROM projects WHERE project_code=?1 AND workspace_code=?2", params![project_code, workspace_code])?;
                            } else {
                                c.execute("UPDATE projects SET status='ARCHIVED',archived_at=?3,updated_at=?4 WHERE project_code=?1 AND workspace_code=?2", params![project_code, workspace_code, now, now])?;
                            }
                        }
                        ChatContainer::Directory { workspace_code, .. } => {
                            for code in actual.directory_codes {
                                if delete {
                                    c.execute("UPDATE topic_memos SET revision=revision+1 WHERE project_code IN (SELECT project_code FROM topic_references WHERE kind='Directory' AND target_code=?1)", [&code])?;
                                    c.execute("DELETE FROM topic_references WHERE kind='Directory' AND target_code=?1", [&code])?;
                                    // Other topics may use this directory only for execution.
                                    // Keep those chats; remove their now-invalid directory reference.
                                    c.execute("UPDATE workspace_session_links SET working_directory_code=NULL, updated_at=?3 WHERE workspace_code=?1 AND working_directory_code=?2", params![workspace_code, code, now])?;
                                    c.execute("DELETE FROM directories WHERE directory_code=?1 AND workspace_code=?2", params![code, workspace_code])?;
                                } else {
                                    c.execute("UPDATE directories SET archived=1 WHERE directory_code=?1 AND workspace_code=?2", params![code, workspace_code])?;
                                }
                            }
                        }
                    }
                    Ok(())
                }).await.map_err(|e| fw::StateError::Backend(e.to_string()))?;
            }
            Ok(())
        }).await.map_err(|error| match error {
            fw::StateError::Conflict => ChatError::SessionLocationChanged,
            fw::StateError::Backend(ref message) if message == "session_directory_cleanup_failed" => ChatError::StorageFailure,
            other => chat_error(other),
        });
        if result.is_ok()
            && let Some(staged) = staged.take()
        {
            staged.commit().map_err(|_| ChatError::StorageFailure)?;
        }
        result
    }
}

fn state_error(error: rusqlite::Error) -> fw::StateError {
    fw::StateError::Backend(error.to_string())
}
