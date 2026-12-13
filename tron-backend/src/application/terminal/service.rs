use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
};

use chrono::Utc;

use crate::{
    application::workspace::WorkspaceService, domain::workspace::WorkspaceError,
    shared::random::random_base64url,
};

use super::{
    IssueTerminalSocketTicketCommand, TerminalError, TerminalSessionAuthorization,
    TerminalSocketTicket,
};

pub const TERMINAL_SOCKET_NAMESPACE: &str = "/terminals";
pub const TERMINAL_SOCKET_PATH: &str = "/socket.io";

const TERMINAL_TICKET_TTL_MILLIS: i64 = 60_000;

#[derive(Clone)]
pub struct TerminalService {
    terminal_working_directory: String,
    runtime_config: Option<crate::application::system_config::BackendRuntimeConfig>,
    framework_host: Option<crate::application::agent::FrameworkHost>,
    tickets: Arc<Mutex<HashMap<String, StoredTerminalSocketTicket>>>,
    workspaces: WorkspaceService,
}

#[derive(Debug, Clone)]
struct StoredTerminalSocketTicket {
    authorization: TerminalSessionAuthorization,
    expires_at: i64,
}

impl TerminalService {
    pub fn new(workspaces: WorkspaceService, terminal_working_directory: String) -> Self {
        Self {
            terminal_working_directory,
            runtime_config: None,
            framework_host: None,
            tickets: Arc::new(Mutex::new(HashMap::new())),
            workspaces,
        }
    }

    pub fn with_framework_host(mut self, host: crate::application::agent::FrameworkHost) -> Self {
        self.framework_host = Some(host);
        self
    }

    pub fn with_runtime_config(
        mut self,
        runtime: crate::application::system_config::BackendRuntimeConfig,
    ) -> Self {
        self.runtime_config = Some(runtime);
        self
    }

    pub fn issue_socket_ticket(
        &self,
        command: IssueTerminalSocketTicketCommand,
    ) -> Result<TerminalSocketTicket, TerminalError> {
        let workspace_code = required(command.workspace_code, TerminalError::WorkspaceRequired)?;
        let user_code = required(command.user_code, TerminalError::UserRequired)?;
        self.authorize_workspace(&workspace_code)?;
        let current_directory = self.resolve_terminal_directory(
            command.working_directory,
            command.session_code,
            &user_code,
        )?;
        let expires_at = Utc::now().timestamp_millis() + TERMINAL_TICKET_TTL_MILLIS;
        let ticket = random_base64url(32);
        let authorization = TerminalSessionAuthorization {
            current_directory,
            user_code,
            workspace_code,
        };

        let mut tickets = self
            .tickets
            .lock()
            .map_err(|_| TerminalError::StorageFailure)?;
        tickets.retain(|_, record| record.expires_at > Utc::now().timestamp_millis());
        tickets.insert(
            ticket.clone(),
            StoredTerminalSocketTicket {
                authorization,
                expires_at,
            },
        );

        Ok(TerminalSocketTicket {
            ticket,
            expires_at,
            socket_path: TERMINAL_SOCKET_PATH.into(),
            socket_namespace: TERMINAL_SOCKET_NAMESPACE.into(),
        })
    }

    fn resolve_terminal_directory(
        &self,
        working_directory: Option<String>,
        session_code: Option<String>,
        user_code: &str,
    ) -> Result<String, TerminalError> {
        let fallback = self
            .runtime_config
            .as_ref()
            .map(|runtime| runtime.snapshot().terminal_working_directory)
            .unwrap_or_else(|| self.terminal_working_directory.clone());
        let working_directory = match optional(working_directory) {
            Some(directory) => Some(directory),
            None => {
                let Some(session_code) = optional(session_code) else {
                    return resolve_non_app_terminal_directory(None, &fallback);
                };
                let host = self
                    .framework_host
                    .as_ref()
                    .ok_or(TerminalError::WorkingDirectoryUnavailable)?;
                Some(
                    host.ensure_session_working_directory(user_code, &session_code)
                        .map_err(|_| TerminalError::WorkingDirectoryUnavailable)?,
                )
            }
        };
        resolve_non_app_terminal_directory(working_directory, &fallback)
    }

    pub fn consume_socket_ticket(
        &self,
        ticket: &str,
    ) -> Result<TerminalSessionAuthorization, TerminalError> {
        let ticket = required(ticket.to_owned(), TerminalError::TicketInvalid)?;
        let record = self
            .tickets
            .lock()
            .map_err(|_| TerminalError::StorageFailure)?
            .remove(&ticket)
            .ok_or(TerminalError::TicketInvalid)?;

        if record.expires_at <= Utc::now().timestamp_millis() {
            return Err(TerminalError::TicketExpired);
        }

        Ok(record.authorization)
    }

    pub fn authorize_workspace(&self, workspace_code: &str) -> Result<(), TerminalError> {
        let workspace_code = required(workspace_code.to_owned(), TerminalError::WorkspaceRequired)?;
        let is_active = self
            .workspaces
            .workspace_is_active(&workspace_code)
            .map_err(map_workspace_error)?;
        if !is_active {
            return Err(TerminalError::WorkspaceArchived);
        }
        Ok(())
    }
}

fn required(value: String, error: TerminalError) -> Result<String, TerminalError> {
    let value = value.trim();
    if value.is_empty() {
        Err(error)
    } else {
        Ok(value.to_owned())
    }
}

fn optional(value: Option<String>) -> Option<String> {
    value.and_then(|value| {
        let value = value.trim();
        (!value.is_empty()).then(|| value.to_owned())
    })
}

fn resolve_non_app_terminal_directory(
    working_directory: Option<String>,
    fallback_directory: &str,
) -> Result<String, TerminalError> {
    let directory = match optional(working_directory) {
        Some(directory) => directory,
        None => required(
            fallback_directory.to_owned(),
            TerminalError::WorkingDirectoryUnavailable,
        )?,
    };
    if !Path::new(&directory).is_dir() {
        return Err(TerminalError::WorkingDirectoryUnavailable);
    }
    Ok(directory)
}

fn map_workspace_error(error: WorkspaceError) -> TerminalError {
    match error {
        WorkspaceError::NotFound | WorkspaceError::InvalidWorkspaceCode => {
            TerminalError::WorkspaceNotFound
        }
        WorkspaceError::DuplicateWorkspaceCode
        | WorkspaceError::WorkspaceNameRequired
        | WorkspaceError::InvalidHierarchy
        | WorkspaceError::ArchivedMutationDenied
        | WorkspaceError::ActiveWorkspaceDeleteDenied
        | WorkspaceError::WorkspaceSessionsBusy
        | WorkspaceError::SessionCleanupFailed
        | WorkspaceError::StorageFailure => TerminalError::StorageFailure,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_existing_working_directory_over_fallback() {
        let target = tempfile::tempdir().expect("temp dir");
        let fallback = tempfile::tempdir().expect("fallback dir");
        let resolved = resolve_non_app_terminal_directory(
            Some(target.path().to_string_lossy().into_owned()),
            &fallback.path().to_string_lossy(),
        )
        .expect("should resolve working directory");
        assert_eq!(resolved, target.path().to_string_lossy());
    }

    #[test]
    fn falls_back_to_default_when_working_directory_is_blank() {
        let fallback = tempfile::tempdir().expect("fallback dir");
        let resolved = resolve_non_app_terminal_directory(
            Some("   ".into()),
            &fallback.path().to_string_lossy(),
        )
        .expect("should fall back when blank");
        assert_eq!(resolved, fallback.path().to_string_lossy());
    }

    #[test]
    fn rejects_nonexistent_working_directory() {
        let fallback = tempfile::tempdir().expect("fallback dir");
        let missing = fallback.path().join("missing-dir");
        let err = resolve_non_app_terminal_directory(
            Some(missing.to_string_lossy().into_owned()),
            &fallback.path().to_string_lossy(),
        )
        .expect_err("should reject missing directory");
        assert_eq!(err, TerminalError::WorkingDirectoryUnavailable);
    }
}
