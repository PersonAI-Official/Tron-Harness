#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueTerminalSocketTicketCommand {
    pub session_code: Option<String>,
    pub workspace_code: String,
    pub working_directory: Option<String>,
    pub user_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSocketTicket {
    pub ticket: String,
    pub expires_at: i64,
    pub socket_path: String,
    pub socket_namespace: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSessionAuthorization {
    pub current_directory: String,
    pub user_code: String,
    pub workspace_code: String,
}
