use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GenerateTerminalCommandRequest {
    pub workspace_code: String,
    pub model_code: Option<String>,
    pub prompt: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IssueTerminalSocketTicketRequest {
    #[serde(default)]
    pub session_code: Option<String>,
    pub workspace_code: String,
    #[serde(default)]
    pub working_directory: Option<String>,
}
