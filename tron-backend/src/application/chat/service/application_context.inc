impl ChatService {
    pub fn ensure_session_directory_available(&self, session_code: &str) -> Result<(), ChatError> {
        let session = self.repository().get_session(session_code)?;
        let Some(code) = session.directory_code.as_deref().or(session.working_directory_code.as_deref()) else {
            return Ok(());
        };
        let directory = self.directories.as_ref().ok_or(ChatError::DirectoryInvalid)?
            .resolve(&session.workspace_code, code).map_err(|_| ChatError::DirectoryInvalid)?;
        if !std::path::Path::new(&directory.canonical_path).is_dir() {
            return Err(ChatError::DirectoryInvalid);
        }
        Ok(())
    }

    pub fn with_execution_memory(
        mut self,
        memory: crate::application::short_term_memory::ShortTermMemoryService,
    ) -> Self {
        self.execution_memory = Some(memory);
        self
    }

    pub fn session_execution_scope(
        &self,
        session_code: &str,
    ) -> Result<AgentExecutionScope, ChatError> {
        let session = self.repository().get_session(session_code)?;
        Ok(self.invocation_execution_scope(&session, None, true)?.unwrap_or_default())
    }

    pub fn session_workspaces(
        &self,
        session_code: &str,
    ) -> Result<Vec<SessionWorkspace>, ChatError> {
        let session = self.repository().get_session(session_code)?;
        let mut items = Vec::new();
        let mut seen = std::collections::HashSet::new();

        if session
            .source_code
            .as_deref()
            .is_some_and(|source| source.starts_with("__assistant:"))
        {
            if let Some(scope) = self.invocation_execution_scope(&session, None, true)? {
                for app in scope.applications {
                    if matches!(
                        app.status,
                        crate::domain::agent::ApplicationDirectoryStatus::MissingDirectory
                            | crate::domain::agent::ApplicationDirectoryStatus::Unavailable
                    ) {
                        continue;
                    }
                    let path = app
                        .working_directory
                        .unwrap_or(app.configured_directory);
                    push_session_workspace(
                        &mut items,
                        &mut seen,
                        app.app_name,
                        path,
                        None,
                        Some(app.app_code),
                        app.is_primary,
                    );
                }
                if let Some(local_directory) = scope.local_directory {
                    push_session_workspace(
                        &mut items,
                        &mut seen,
                        String::new(),
                        local_directory,
                        None,
                        None,
                        true,
                    );
                }
                for directory in scope.allowed_local_directories {
                    push_session_workspace(
                        &mut items,
                        &mut seen,
                        String::new(),
                        directory,
                        None,
                        None,
                        false,
                    );
                }
            }
            return Ok(items);
        }

        if let Some(code) = session
            .directory_code
            .as_deref()
            .or(session.working_directory_code.as_deref())
            && let Some(directories) = self.directories.as_ref()
            && let Ok(directory) = directories.resolve(&session.workspace_code, code)
        {
            push_session_workspace(
                &mut items,
                &mut seen,
                directory.display_name,
                directory.canonical_path,
                Some(directory.directory_code),
                None,
                true,
            );
        }

        if let Some(project_code) = session.project_code.as_deref() {
            if let Some(topics) = &self.topics
                && let Ok(memo) = topics.get(session.user_code.as_deref().unwrap_or(""), project_code)
            {
                for reference in memo.references {
                    if reference.kind == crate::domain::topic::TopicReferenceKind::Directory
                        && reference.available
                        && let Some(path) = reference.directory_path
                    {
                        push_session_workspace(
                            &mut items,
                            &mut seen,
                            reference.label,
                            path,
                            Some(reference.target_code),
                            None,
                            false,
                        );
                    }
                }
            }

            if let Some(projects) = self.projects.as_ref()
                && let Ok(mut scope) = projects.execution_scope(
                    &session.workspace_code,
                    project_code,
                    session.task_code.clone(),
                )
            {
                if let Some(memory) = &self.execution_memory
                    && let Ok(Some(detail)) =
                        memory.context_detail(&session.session_code, "applicationContext")
                    && let Some(previous) = detail
                        .get("executionScope")
                        .cloned()
                        .and_then(|value| serde_json::from_value::<AgentExecutionScope>(value).ok())
                {
                    projects.restore_execution_directories(&mut scope, &previous);
                }

                for app in scope.applications {
                    if matches!(
                        app.status,
                        crate::domain::agent::ApplicationDirectoryStatus::MissingDirectory
                            | crate::domain::agent::ApplicationDirectoryStatus::Unavailable
                    ) {
                        continue;
                    }
                    let path = app
                        .working_directory
                        .unwrap_or(app.configured_directory);
                    push_session_workspace(
                        &mut items,
                        &mut seen,
                        app.app_name,
                        path,
                        None,
                        Some(app.app_code),
                        app.is_primary,
                    );
                }
            }
        }

        Ok(items)
    }

    pub(super) fn invocation_execution_scope(
        &self,
        session: &ChatSession,
        requested_workspace: Option<&str>,
        continuation: bool,
    ) -> Result<Option<AgentExecutionScope>, ChatError> {
        if !session.source_code.as_deref().is_some_and(|source| source.starts_with("__assistant:")) {
            return self.project_execution_scope(session);
        }
        // User submissions always capture a fresh workspace. Only continuation
        // of an existing run may recover its persisted execution context.
        let scope = if continuation {
            self.execution_memory.as_ref()
                .map(|memory| memory.context_detail(&session.session_code, "applicationContext"))
                .transpose().map_err(|_| ChatError::StorageFailure)?
                .flatten()
                .and_then(|detail| detail.get("executionScope").cloned())
                .map(serde_json::from_value::<AgentExecutionScope>)
                .transpose().map_err(|_| ChatError::StorageFailure)?
                .unwrap_or_default()
        } else {
            AgentExecutionScope {
                workspace_code: requested_workspace.map(str::trim).filter(|code| !code.is_empty()).map(str::to_owned),
                task_code: session.task_code.clone(),
                ..Default::default()
            }
        };
        Ok(Some(scope))
    }

    pub(super) fn project_execution_scope(
        &self,
        session: &ChatSession,
    ) -> Result<Option<AgentExecutionScope>, ChatError> {
        let working = session.directory_code.as_deref().or(session.working_directory_code.as_deref());
        let mut scope = if let Some(project_code) = session.project_code.as_deref() {
            let projects = self.projects.as_ref().ok_or(ChatError::ProjectInvalid)?;
            let mut scope = projects.execution_scope(&session.workspace_code, project_code, session.task_code.clone())
                .map_err(|_| ChatError::ProjectInvalid)?;
            if let Some(memory) = &self.execution_memory {
                let detail = memory.context_detail(&session.session_code, "applicationContext").map_err(|_| ChatError::StorageFailure)?;
                if let Some(previous) = detail.and_then(|detail| detail.get("executionScope").cloned())
                    .and_then(|value| serde_json::from_value::<AgentExecutionScope>(value).ok()) {
                    projects.restore_execution_directories(&mut scope, &previous);
                }
            }
            if let Some(topics) = &self.topics {
                let memo = topics.get(session.user_code.as_deref().unwrap_or(""), project_code).map_err(|_| ChatError::ProjectInvalid)?;
                for reference in memo.references {
                    if let Some(path) = reference.directory_path {
                        if !scope.allowed_local_directories.contains(&path) { scope.allowed_local_directories.push(path); }
                    }
                }
            }
            scope
        } else if working.is_some() {
            AgentExecutionScope { task_code: session.task_code.clone(), ..Default::default() }
        } else {
            return Ok(None);
        };
        if let Some(code) = working {
            let directory = self.directories.as_ref().ok_or(ChatError::DirectoryInvalid)?
                .resolve(&session.workspace_code, code).map_err(|_| ChatError::DirectoryInvalid)?;
            let path = directory.canonical_path;
            if !scope.allowed_local_directories.contains(&path) { scope.allowed_local_directories.push(path.clone()); }
            if !scope.applications.iter().any(|app| app.working_directory.as_deref() == Some(path.as_str())) {
                scope.app_code = None;
                scope.repository_url = None;
                scope.branch_name = None;
            }
            scope.local_directory = Some(path);
        }
        Ok(Some(scope))
    }
}

fn push_session_workspace(
    items: &mut Vec<SessionWorkspace>,
    seen: &mut std::collections::HashSet<std::path::PathBuf>,
    name: String,
    path: String,
    directory_code: Option<String>,
    app_code: Option<String>,
    is_primary: bool,
) {
    let trimmed = path.trim();
    if trimmed.is_empty() || !std::path::Path::new(trimmed).is_dir() {
        return;
    }
    let canonical =
        std::fs::canonicalize(trimmed).unwrap_or_else(|_| std::path::PathBuf::from(trimmed));
    if !seen.insert(canonical.clone()) {
        return;
    }
    let display_name = if name.trim().is_empty() {
        canonical
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or(trimmed)
            .to_owned()
    } else {
        name
    };
    items.push(SessionWorkspace {
        name: display_name,
        path: canonical.to_string_lossy().into_owned(),
        directory_code,
        app_code,
        is_primary,
    });
}
