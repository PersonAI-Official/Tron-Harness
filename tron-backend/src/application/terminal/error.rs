use std::{error::Error, fmt};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalError {
    WorkspaceRequired,
    UserRequired,
    WorkingDirectoryUnavailable,
    WorkspaceArchived,
    WorkspaceNotFound,
    SessionNotFound,
    SessionForbidden,
    TicketInvalid,
    TicketExpired,
    StorageFailure,
}

impl fmt::Display for TerminalError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WorkspaceRequired => formatter.write_str("workspaceCode is required"),
            Self::UserRequired => formatter.write_str("authenticated user is required"),
            Self::WorkingDirectoryUnavailable => {
                formatter.write_str("terminal working directory is unavailable")
            }
            Self::WorkspaceArchived => formatter.write_str("terminal workspace must be active"),
            Self::WorkspaceNotFound => formatter.write_str("terminal workspace was not found"),
            Self::SessionNotFound => formatter.write_str("terminal session was not found"),
            Self::SessionForbidden => formatter.write_str("terminal session access is forbidden"),
            Self::TicketInvalid => formatter.write_str("terminal socket ticket is invalid"),
            Self::TicketExpired => formatter.write_str("terminal socket ticket has expired"),
            Self::StorageFailure => formatter.write_str("terminal ticket storage failed"),
        }
    }
}

impl Error for TerminalError {}
