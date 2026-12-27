//! Stable product-owned working directories; never borrow the backend process cwd.
use super::*;
use crate::domain::agent::{AgentExecutionScope, AgentRunContext};
use sha2::{Digest, Sha256};
use std::io::Write;

/// Session-owned plan location relative to the managed session directory.
pub(crate) const SESSION_PLAN_RELATIVE_PATH: &str = ".tron/plan.md";

fn plan_path_component_checked(path: &std::path::Path, label: &str) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err(format!(
            "{label} must not be a symbolic link: {}",
            path.display()
        )),
        Ok(metadata) if !metadata.is_dir() => {
            Err(format!("{label} is not a directory: {}", path.display()))
        }
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("could not inspect {label}: {error}")),
    }
}

fn component(value: &str) -> String {
    if !value.is_empty()
        && value != "."
        && value != ".."
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        value.to_owned()
    } else {
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(value.as_bytes()))
    }
}

/// Roll back staged filesystem changes when a container transaction fails.
pub(crate) struct StagedSessionDirectories {
    paths: Vec<(PathBuf, PathBuf)>,
}

impl StagedSessionDirectories {
    pub(crate) fn commit(mut self) -> Result<(), String> {
        let mut failure = None;
        for (_, staged) in self.paths.drain(..) {
            let result = if staged.is_symlink() {
                fs::remove_file(&staged)
            } else {
                fs::remove_dir_all(&staged)
            };
            if let Err(error) = result {
                tracing::error!(path = %staged.display(), %error, "could not remove staged directory after committed deletion");
                failure = Some(format!("{}: {error}", staged.display()));
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// Remove staged directories off the request path. The rename that staged
    /// them already made the deletion atomic, so a slow `remove_dir_all` (large
    /// session workspace) must not delay the response or hold the database
    /// write transaction; a failure only leaves an unreferenced `.deleting-*`
    /// directory for later cleanup. Detaching the paths also disables the
    /// rollback in `Drop`, which would otherwise restore a deleted session.
    pub(crate) fn commit_detached(mut self) {
        let paths = std::mem::take(&mut self.paths);
        if paths.is_empty() {
            return;
        }
        if let Err(error) = std::thread::Builder::new()
            .name("session-directory-cleanup".into())
            .spawn(move || {
                for (_, staged) in paths {
                    let result = if staged.is_symlink() {
                        fs::remove_file(&staged)
                    } else {
                        fs::remove_dir_all(&staged)
                    };
                    if let Err(error) = result {
                        tracing::error!(path = %staged.display(), %error, "could not remove staged session directory after committed deletion");
                    }
                }
            })
        {
            tracing::error!(%error, "could not start session directory cleanup; staged directories remain");
        }
    }
}

impl Drop for StagedSessionDirectories {
    fn drop(&mut self) {
        for (original, staged) in self.paths.iter().rev() {
            if let Err(error) = fs::rename(staged, original) {
                tracing::error!(path = %original.display(), staged = %staged.display(), %error, "could not restore session directory after rolled back deletion");
            }
        }
    }
}

/// Profiles created before the Assistant rename keep assistant work directories
/// under the former `dudes` name; move the tree once so their files stay reachable.
fn migrate_legacy_assistant_directory(root: &std::path::Path) {
    let legacy = root.join("dudes");
    let current = root.join("assistants");
    if current.exists() || !legacy.is_dir() {
        return;
    }
    if let Err(error) = fs::rename(&legacy, &current) {
        tracing::warn!(path = %legacy.display(), %error, "could not move legacy assistant work directory");
    }
}

impl FrameworkHost {
    /// dsh's immutable session cwd identifies the shared UI group. The CLI
    /// adapter sets effective cwd and standing write root to the actual task.
    pub(crate) fn dsh_workspace_options(
        &self,
    ) -> eliteforge_agent_capability_official_local_first::external::DshWorkspaceOptions {
        eliteforge_agent_capability_official_local_first::external::DshWorkspaceOptions {
            directory: self.0.path.with_extension("workspaces").join("sessions"),
            title: "Tron harness".into(),
        }
    }

    fn managed_working_directory(&self, kind: &str, user: Option<&str>, id: &str) -> PathBuf {
        let root = self.0.path.with_extension("workspaces");
        if kind == "assistants" {
            migrate_legacy_assistant_directory(&root);
        }
        root.join(kind)
            .join(component(user.unwrap_or("system")))
            .join(component(id))
    }

    pub(crate) fn ensure_session_working_directory(
        &self,
        user_code: &str,
        session_code: &str,
    ) -> Result<String, String> {
        if session_code.trim().is_empty() {
            return Err("session code must not be empty".into());
        }
        let directory = self.managed_working_directory("sessions", Some(user_code), session_code);
        fs::create_dir_all(&directory)
            .map_err(|error| format!("could not prepare session working directory: {error}"))?;
        let directory = crate::shared::path::canonicalize(&directory)
            .map_err(|error| format!("could not resolve session working directory: {error}"))?;
        Ok(directory.to_string_lossy().into_owned())
    }

    pub(crate) async fn stage_session_working_directories(
        &self,
        sessions: Vec<(String, Option<String>)>,
    ) -> Result<StagedSessionDirectories, String> {
        for (session, _) in &sessions {
            self.invalidate_file_session(session).await?;
        }
        let root = self.0.path.with_extension("workspaces");
        let directories = sessions
            .into_iter()
            .map(|(session, user)| {
                self.managed_working_directory("sessions", user.as_deref(), &session)
            })
            .collect::<Vec<_>>();
        tokio::task::spawn_blocking(move || {
            let mut staged = StagedSessionDirectories { paths: Vec::new() };
            'directory: for directory in directories {
                for parent in [
                    root.clone(),
                    root.join("sessions"),
                    directory.parent().unwrap().to_owned(),
                ] {
                    match fs::symlink_metadata(&parent) {
                        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                        }
                        Ok(_) => {
                            return Err(format!(
                                "session working directory parent is not managed: {}",
                                parent.display()
                            ));
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                            continue 'directory;
                        }
                        Err(error) => {
                            return Err(format!(
                                "could not inspect session working directory: {error}"
                            ));
                        }
                    }
                }
                match fs::symlink_metadata(&directory) {
                    Ok(metadata) if metadata.is_dir() || metadata.file_type().is_symlink() => {}
                    Ok(_) => {
                        return Err(format!(
                            "session working path is not a directory: {}",
                            directory.display()
                        ));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(error) => {
                        return Err(format!(
                            "could not inspect session working directory: {error}"
                        ));
                    }
                }
                let target =
                    directory.with_file_name(format!(".deleting-{:032x}", rand::random::<u128>()));
                match fs::rename(&directory, &target) {
                    Ok(()) => staged.paths.push((directory, target)),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err(format!(
                            "could not stage session working directory: {error}"
                        ));
                    }
                }
            }
            Ok(staged)
        })
        .await
        .map_err(|error| error.to_string())?
    }

    pub(super) fn delegated_execution_scope(
        &self,
        context: &AgentRunContext,
        raw: &str,
    ) -> Result<AgentExecutionScope, String> {
        let directory =
            crate::application::agent::business_tools::delegated_working_directory(context, raw)
                .map_err(|error| error.to_string())?;
        let mut scope = context.execution_scope.clone();
        let inspector = self
            .0
            .collaboration_builder
            .get()
            .and_then(std::sync::Weak::upgrade)
            .and_then(|builder| builder.directory_inspector());
        if let Some(inspector) = &inspector {
            scope.branch_name = inspector.inspect(&directory).branch_name;
        }
        scope.local_directory = Some(directory);
        Ok(scope)
    }
    pub(crate) fn prepare_working_directory(
        &self,
        context: &mut AgentRunContext,
    ) -> Result<(), String> {
        if let Some(directory) = &context.execution_scope.local_directory {
            if directory.trim().is_empty() {
                return Err("configured working directory must not be empty".into());
            }
            if context.execution_scope.allowed_local_directories.is_empty() {
                context
                    .execution_scope
                    .allowed_local_directories
                    .push(directory.clone());
            }
            // An explicitly selected directory is authoritative, even if missing.
            // The executor must report that error instead of silently replacing it.
            return Ok(());
        }
        let (kind, id) = match context
            .collaboration_owner
            .as_ref()
            .filter(|owner| owner.kind == "ASSISTANT")
        {
            Some(owner) => ("assistants", owner.code.as_str()),
            None => (
                "sessions",
                context
                    .conversation_code
                    .as_deref()
                    .unwrap_or(&context.run_code),
            ),
        };
        let directory = self.managed_working_directory(kind, context.user_code.as_deref(), id);
        fs::create_dir_all(&directory)
            .map_err(|error| format!("could not prepare session working directory: {error}"))?;
        let directory = crate::shared::path::canonicalize(&directory)
            .map_err(|error| format!("could not resolve session working directory: {error}"))?;
        let directory = directory.to_string_lossy().into_owned();
        context
            .execution_scope
            .allowed_local_directories
            .push(directory.clone());
        context.execution_scope.local_directory = Some(directory);
        Ok(())
    }

    /// Validate the managed directory chain used by the session plan and return
    /// the plan path. Missing directories are valid for reads; symlinks or
    /// non-directory ancestors are always rejected so the plan cannot escape its
    /// managed session directory.
    fn checked_session_plan_path(
        &self,
        user_code: Option<&str>,
        session_code: &str,
    ) -> Result<(PathBuf, PathBuf, bool), String> {
        let session_code = session_code.trim();
        if session_code.is_empty() {
            return Err("session code must not be empty".into());
        }
        let root = self.0.path.with_extension("workspaces");
        let sessions = root.join("sessions");
        let session_dir = self.managed_working_directory("sessions", user_code, session_code);
        let user_dir = session_dir
            .parent()
            .ok_or_else(|| "session working directory has no parent".to_owned())?
            .to_path_buf();
        let tron_dir = session_dir.join(".tron");
        let mut complete = true;
        for (path, label) in [
            (&root, "workspace root"),
            (&sessions, "sessions root"),
            (&user_dir, "session user directory"),
            (&session_dir, "session working directory"),
            (&tron_dir, "session plan directory"),
        ] {
            if !plan_path_component_checked(path, label)? {
                complete = false;
                break;
            }
        }
        let plan_path = tron_dir.join("plan.md");
        if complete {
            match fs::symlink_metadata(&plan_path) {
                Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
                    return Err(format!(
                        "session plan path is not a regular file: {}",
                        plan_path.display()
                    ));
                }
                Ok(_) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!("could not inspect session plan path: {error}"));
                }
            }
        }
        Ok((session_dir, plan_path, complete))
    }

    /// Managed path of the session's persisted plan (`<session>/.tron/plan.md`).
    pub(crate) fn session_plan_path(
        &self,
        user_code: Option<&str>,
        session_code: &str,
    ) -> Result<PathBuf, String> {
        self.checked_session_plan_path(user_code, session_code)
            .map(|(_, plan_path, _)| plan_path)
    }

    /// Atomically replace the session's plan Markdown file. Returns
    /// `(relative_path, sha256_hex, byte_size)`.
    pub(crate) fn write_session_plan_file(
        &self,
        user_code: Option<&str>,
        session_code: &str,
        content: &str,
    ) -> Result<(String, String, u64), String> {
        let (session_dir, plan_path, complete) =
            self.checked_session_plan_path(user_code, session_code)?;
        let tron_dir = session_dir.join(".tron");
        if !complete {
            fs::create_dir_all(&tron_dir)
                .map_err(|error| format!("could not prepare session plan directory: {error}"))?;
            // Re-check after creation so a racing symlink cannot redirect the write.
            for (path, label) in [
                (&session_dir, "session working directory"),
                (&tron_dir, "session plan directory"),
            ] {
                if !plan_path_component_checked(path, label)? {
                    return Err(format!("{label} is unavailable after preparation"));
                }
            }
            if let Ok(metadata) = fs::symlink_metadata(&plan_path)
                && (metadata.file_type().is_symlink() || !metadata.is_file())
            {
                return Err(format!(
                    "session plan path is not a regular file: {}",
                    plan_path.display()
                ));
            }
        }
        let bytes = content.as_bytes();
        let sha256_hex = format!("{:x}", Sha256::digest(bytes));
        let byte_size = bytes.len() as u64;
        let temp_path = tron_dir.join(".plan.md.tmp");
        match fs::symlink_metadata(&temp_path) {
            Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
                return Err(format!(
                    "session plan temporary path is a directory: {}",
                    temp_path.display()
                ));
            }
            Ok(_) => {
                fs::remove_file(&temp_path).map_err(|error| {
                    format!("could not clear session plan temporary file: {error}")
                })?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "could not inspect session plan temporary file: {error}"
                ));
            }
        }
        let write_result = (|| -> Result<(), String> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp_path)
                .map_err(|error| {
                    format!("could not create session plan temporary file: {error}")
                })?;
            file.write_all(bytes)
                .map_err(|error| format!("could not write session plan file: {error}"))?;
            file.sync_all()
                .map_err(|error| format!("could not flush session plan file: {error}"))?;
            drop(file);
            fs::rename(&temp_path, &plan_path)
                .map_err(|error| format!("could not replace session plan file: {error}"))
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&temp_path);
        }
        write_result?;
        Ok((SESSION_PLAN_RELATIVE_PATH.to_owned(), sha256_hex, byte_size))
    }

    /// Read the session's plan Markdown, or `None` when it has not been written.
    pub(crate) fn read_session_plan_file(
        &self,
        user_code: Option<&str>,
        session_code: &str,
    ) -> Result<Option<String>, String> {
        let plan_path = self.session_plan_path(user_code, session_code)?;
        match fs::read_to_string(&plan_path) {
            Ok(content) => Ok(Some(content)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("could not read session plan file: {error}")),
        }
    }

    /// Copy a persisted plan file to another session, used when branching a
    /// conversation. Returns whether a source plan file existed.
    pub(crate) fn copy_session_plan_file(
        &self,
        source_user: Option<&str>,
        source_session: &str,
        target_user: Option<&str>,
        target_session: &str,
    ) -> Result<bool, String> {
        let Some(content) = self.read_session_plan_file(source_user, source_session)? else {
            return Ok(false);
        };
        self.write_session_plan_file(target_user, target_session, &content)?;
        Ok(true)
    }
}
