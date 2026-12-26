use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlatformMcpGatewayConfig {
    pub gateway_enabled: bool,
    pub variables_endpoint_enabled: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpServerAuthKind {
    None,
    BearerStatic,
    /// Credentials are leased from an `ExternalAccount` connection instead of
    /// being stored on the server record.
    ExternalAccount,
    /// Standard MCP OAuth 2.1 dynamic discovery with encrypted credentials
    /// stored by the external-account vault (`provider_id = mcp:<server_code>`).
    McpOAuth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum McpElicitationMode {
    /// In-flight elicitation in interactive runs; non-interactive runs use the
    /// declarative fallback URL when one is configured.
    #[default]
    Auto,
    Disabled,
    /// Interactive runs keep in-flight elicitation; non-interactive runs switch
    /// to `fallback_url` and never declare elicitation capability.
    FallbackOnHeadless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpServerTransportKind {
    StreamableHttp,
    Stdio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum McpHealthStatus {
    NeverChecked,
    Healthy,
    Unhealthy,
}

/// Local, side-effect-free authentication readiness of one MCP server.
///
/// Values are frozen by the cross-layer contract: the HTTP wire form uses the
/// snake_case names below and `McpAuthReadiness` serializes camelCase fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpAuthReadinessStatus {
    #[serde(rename = "ready")]
    Ready,
    /// The OAuth client (client credentials / MCP OAuth discovery) is not set up yet.
    #[serde(rename = "oauth_client_required")]
    OAuthClientRequired,
    /// No connected account of the required kind/provider exists for this owner.
    #[serde(rename = "account_not_connected")]
    AccountNotConnected,
    /// The connected account has not granted every scope the server requires.
    #[serde(rename = "missing_scopes")]
    MissingScopes,
    /// The connected account was revoked or must be reauthorized.
    #[serde(rename = "reauth_required")]
    ReauthRequired,
    /// A static token or a referenced credential variable is missing.
    #[serde(rename = "credentials_missing")]
    CredentialsMissing,
}

impl McpAuthReadinessStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::OAuthClientRequired => "oauth_client_required",
            Self::AccountNotConnected => "account_not_connected",
            Self::MissingScopes => "missing_scopes",
            Self::ReauthRequired => "reauth_required",
            Self::CredentialsMissing => "credentials_missing",
        }
    }
}

/// Pure local readiness snapshot of one MCP server.
///
/// This never performs network I/O, token refresh or credential writes; it is
/// safe to evaluate before every connection attempt and in listing requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpAuthReadiness {
    pub status: McpAuthReadinessStatus,
    pub ready: bool,
    /// Optional localized human-readable reason; `None` when ready.
    pub message: Option<String>,
    pub account_kind: Option<String>,
    pub provider_id: Option<String>,
    pub provider_name: Option<String>,
    pub missing_scopes: Vec<String>,
    pub action_href: Option<String>,
}

impl McpAuthReadiness {
    /// Deep link for account-backed servers (ExternalAccount etc.).
    pub const EXTERNAL_ACCOUNTS_HREF: &'static str = "/settings/external-accounts";
    /// Deep link for missing credential variables (`credentials_missing`).
    pub const VARIABLES_HREF: &'static str = "/settings/variables";
    /// Prefix of the MCP OAuth server detail deep link.
    pub const MCP_SERVER_DETAIL_HREF_PREFIX: &'static str =
        "/settings/mcp-servers/detail?serverCode=";

    pub fn ready() -> Self {
        Self {
            status: McpAuthReadinessStatus::Ready,
            ready: true,
            message: None,
            account_kind: None,
            provider_id: None,
            provider_name: None,
            missing_scopes: Vec::new(),
            action_href: None,
        }
    }

    /// A not-ready snapshot with a caller-chosen action deep link.
    ///
    /// The link depends on auth kind and status: missing credential variables
    /// go to `/settings/variables`, MCP OAuth servers to their detail page and
    /// other account-backed servers to `/settings/external-accounts`. `ready`
    /// snapshots never carry an action link.
    pub fn not_ready(
        status: McpAuthReadinessStatus,
        message: String,
        account_kind: Option<String>,
        provider_id: Option<String>,
        provider_name: Option<String>,
        missing_scopes: Vec<String>,
        action_href: Option<String>,
    ) -> Self {
        let ready = status == McpAuthReadinessStatus::Ready;
        Self {
            status,
            ready,
            message: if ready { None } else { Some(message) },
            account_kind,
            provider_id,
            provider_name,
            missing_scopes,
            action_href: if ready { None } else { action_href },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformMcpServerStatusFilter {
    Enabled,
    Disabled,
    Healthy,
    Unhealthy,
    NeverChecked,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlatformMcpServerListQuery {
    pub search: Option<String>,
    pub status: Option<PlatformMcpServerStatusFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformMcpServerRecord {
    pub server_code: String,
    pub name: String,
    pub description: Option<String>,
    pub transport_kind: McpServerTransportKind,
    pub url: String,
    pub auth_kind: McpServerAuthKind,
    /// HTTP/event representation strips server-managed discovery state
    /// (`auth_payload.oauth`: provider spec, encrypted client secret). Storage
    /// uses the explicit repository columns and keeps the full value.
    #[serde(serialize_with = "serialize_mcp_auth_payload")]
    pub auth_payload: Option<Value>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub headers_variable_refs: BTreeMap<String, String>,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env_variable_refs: BTreeMap<String, String>,
    #[serde(default)]
    pub env_passthrough_refs: Vec<String>,
    pub working_directory: Option<String>,
    /// Headless/unattended fallback endpoint, typically a `/mcp/v1self` style
    /// non-interactive server variant.
    #[serde(default)]
    pub fallback_url: Option<String>,
    #[serde(default)]
    pub elicitation_mode: McpElicitationMode,
    #[serde(default = "default_skills_enabled")]
    pub skills_enabled: bool,
    /// Negotiated MCP protocol version recorded by the last successful health
    /// check.
    #[serde(default)]
    pub mcp_protocol_version: Option<String>,
    /// Read-only preview of SEP-2640 skills discovered by the health check.
    /// Display only; it never gates skill loading at run time.
    #[serde(default)]
    pub discovered_skills_preview: Option<Value>,
    pub enabled: bool,
    pub last_health_status: McpHealthStatus,
    pub last_health_message: Option<String>,
    pub last_health_checked_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct CreatePlatformMcpServerCommand {
    pub server_code: String,
    pub name: String,
    pub description: Option<String>,
    pub transport_kind: McpServerTransportKind,
    pub url: String,
    pub auth_kind: McpServerAuthKind,
    pub auth_payload: Option<Value>,
    pub headers: BTreeMap<String, String>,
    pub headers_variable_refs: BTreeMap<String, String>,
    pub command: String,
    pub args: Vec<String>,
    pub env_variable_refs: BTreeMap<String, String>,
    pub env_passthrough_refs: Vec<String>,
    pub working_directory: Option<String>,
    pub fallback_url: Option<String>,
    pub elicitation_mode: McpElicitationMode,
    pub skills_enabled: bool,
}

#[derive(Debug, Clone)]
pub struct UpdatePlatformMcpServerCommand {
    pub name: String,
    pub description: Option<String>,
    pub transport_kind: McpServerTransportKind,
    pub url: String,
    pub auth_kind: McpServerAuthKind,
    pub auth_payload: Option<Value>,
    pub headers: BTreeMap<String, String>,
    pub headers_variable_refs: BTreeMap<String, String>,
    pub command: String,
    pub args: Vec<String>,
    pub env_variable_refs: BTreeMap<String, String>,
    pub env_passthrough_refs: Vec<String>,
    pub working_directory: Option<String>,
    pub fallback_url: Option<String>,
    pub elicitation_mode: McpElicitationMode,
    pub skills_enabled: bool,
}

const fn default_skills_enabled() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct UpdatePlatformMcpGatewayCommand {
    pub gateway_enabled: bool,
    pub variables_endpoint_enabled: bool,
}

#[derive(Debug, Clone)]
pub struct VerifyPlatformMcpServerDraftCommand {
    pub workspace_code: Option<String>,
    pub definition: CreatePlatformMcpServerCommand,
}

#[derive(Debug, Clone, Default)]
pub struct VerifyPlatformMcpServerCommand {
    pub workspace_code: Option<String>,
    pub definition: Option<UpdatePlatformMcpServerCommand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkspaceMcpServerSource {
    Platform,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceMcpServerListQuery {
    pub search: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceEffectiveMcpServerRecord {
    pub server_code: String,
    pub name: String,
    pub description: Option<String>,
    pub enabled: bool,
    pub platform_enabled: bool,
    pub effective_enabled: bool,
    pub source: WorkspaceMcpServerSource,
    pub workspace_override_disabled: bool,
    pub last_health_status: McpHealthStatus,
    pub last_health_message: Option<String>,
    pub last_health_checked_at: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone)]
pub struct WorkspaceMcpServerPolicy {
    pub workspace_code: String,
    pub server_code: String,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpDeleteResult {
    pub server_code: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTransportAvailability {
    pub gateway_enabled: bool,
    pub variables_endpoint_enabled: bool,
}

/// Serializes a server record without its server-managed OAuth discovery state.
///
/// `auth_payload.oauth` contains the persisted provider contract and an
/// encrypted client-secret envelope. HTTP responses, AG-UI/audit payloads and
/// agent tool observations serialize `PlatformMcpServerRecord`, so the field
/// serializer removes that subtree while leaving caller-controlled auth fields
/// (`tokenRef`, `accountKind`, `scopes`, ...) and the persisted value untouched.
fn serialize_mcp_auth_payload<S>(
    value: &Option<Value>,
    serializer: S,
) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match value {
        Some(payload) => {
            let mut sanitized = payload.clone();
            if let Some(object) = sanitized.as_object_mut() {
                object.remove("oauth");
            }
            serde::Serialize::serialize(&sanitized, serializer)
        }
        None => serializer.serialize_none(),
    }
}
