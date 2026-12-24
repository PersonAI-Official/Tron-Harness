use serde::Serialize;

use crate::application::mcp::{McpOAuthAuthorizeView, McpOAuthDisconnectView, McpOAuthStatusView};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthAuthorizeResponse {
    provider_id: String,
    account_kind: String,
    session_id: String,
    authorize_url: String,
    expires_at: i64,
}

impl From<McpOAuthAuthorizeView> for McpOAuthAuthorizeResponse {
    fn from(view: McpOAuthAuthorizeView) -> Self {
        Self {
            provider_id: view.provider_id,
            account_kind: view.account_kind,
            session_id: view.session_id,
            authorize_url: view.authorize_url,
            expires_at: view.expires_at,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthStatusResponse {
    provider_id: String,
    account_kind: String,
    authorized: bool,
    account_code: Option<String>,
    status: Option<String>,
    granted_scopes: Vec<String>,
    last_error: Option<String>,
}

impl From<McpOAuthStatusView> for McpOAuthStatusResponse {
    fn from(view: McpOAuthStatusView) -> Self {
        Self {
            provider_id: view.provider_id,
            account_kind: view.account_kind,
            authorized: view.authorized,
            account_code: view.account_code,
            status: view.status,
            granted_scopes: view.granted_scopes,
            last_error: view.last_error,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthDisconnectResponse {
    provider_id: String,
    disconnected: bool,
}

impl From<McpOAuthDisconnectView> for McpOAuthDisconnectResponse {
    fn from(view: McpOAuthDisconnectView) -> Self {
        Self {
            provider_id: view.provider_id,
            disconnected: view.disconnected,
        }
    }
}
