use super::auth_provider::BrokerMcpAuthProvider;
use super::oauth::{MCP_OAUTH_ACCOUNT_KIND, mcp_oauth_provider_id};
use super::{McpNotification, McpService};
use crate::application::agent::invocation::agui_warning::{
    McpRuntimeEventContext, publish_mcp_runtime_event,
};
use crate::application::agent::tool_framework::FrameworkToolRegistryExt;
use crate::application::external_account::{
    ExternalAccountReadiness, ExternalAccountReadinessStatus,
};
use crate::domain::{
    agent::{EffectiveTool, McpAccessMode, ToolRegistry},
    mcp::{
        McpAuthReadiness, McpAuthReadinessStatus, McpElicitationMode as ServerElicitationMode,
        McpError, McpHealthStatus, McpServerAuthKind, McpServerTransportKind,
        PlatformMcpServerRecord,
    },
};
use eliteforge_agent_core as fw;
use eliteforge_agent_official_plugin_tools_mcp::{
    ElicitResult, ElicitationAction, MCP_ELICITATION_PRESENTATION_KIND, McpClient, McpConfig,
    McpElicitationError, McpElicitationHandler, McpElicitationMode as PluginElicitationMode,
    McpElicitationPresentation, McpElicitationRequest, McpError as PluginMcpError,
    McpHttpAuthProvider, McpMrtrMode, McpSkill, McpSkillCatalog, McpSkillProvider,
    McpStdioFraming, McpTransport, input_responses_from_value, mcp_tool_failure,
};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;

use crate::application::mcp::{
    McpElicitationDecision, McpElicitationEventPublisher, McpElicitationHub,
    McpElicitationRequestMode, McpPendingElicitation,
};

/// Budget for establishing an MCP connection: spawning a stdio child and
/// completing the `initialize` handshake, including TLS for remote servers.
///
/// Health checks, tool discovery and Agent runs all use the same config, so
/// slow-starting hosted and legacy-protocol servers get one consistent
/// allowance. Per-request and elicitation budgets are configured separately.
const MCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Lifetime of one pending in-flight MCP elicitation prompt in the hub.
const MCP_ELICITATION_TTL: Duration = Duration::from_secs(600);
/// Grace window so the hub's TTL branch fires before the MCP client's outer
/// `run_elicitation` timeout, preserving the `Expired` vs `Cancelled` reason.
const MCP_ELICITATION_CLIENT_TIMEOUT_GRACE: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub(crate) struct RuntimeToolMaterialization {
    pub tools: Vec<EffectiveTool>,
    pub descriptors: Vec<fw::ToolDescriptor>,
    pub skill_providers: fw::RunSkillProviders,
    pub dynamic_skill_names: Vec<String>,
    pub warnings: Vec<RuntimeMcpWarning>,
    /// Call name -> owning capability pack for runtime-discovered MCP tools.
    /// `ToolDescriptor` has no provenance field, so the caller applies this to
    /// the catalog records before assignment-mode filtering (P0-6).
    pub pack_owners: HashMap<String, String>,
    /// Call name -> the category assigned to the runtime MCP tool. Pack-owned
    /// tools use `pack.<id>`; ordinary platform MCP tools use `tron.platform`.
    pub categories: HashMap<String, fw::ToolCategory>,
}

#[derive(Debug, Clone)]
pub(crate) struct RuntimeMcpWarning {
    pub server_code: String,
    pub server_name: String,
    pub message: String,
}

/// One MCP tool of a capability pack exposed through the pack surface tools
/// endpoint. Contains no executor/provenance beyond the public projection.
#[derive(Debug, Clone)]
pub(crate) struct SurfaceMcpTool {
    pub call_name: String,
    pub tool_id: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

/// Error from a direct surface MCP invocation. `Indeterminate` mirrors
/// `ToolError::Indeterminate` so HTTP callers can tell clients not to retry
/// blindly after a timeout/trap/cancel.
#[derive(Debug, Clone)]
pub(crate) enum SurfaceMcpInvokeError {
    Failed(String),
    Indeterminate(String),
}

impl std::fmt::Display for SurfaceMcpInvokeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(message) | Self::Indeterminate(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for SurfaceMcpInvokeError {}

impl From<fw::ToolError> for SurfaceMcpInvokeError {
    fn from(error: fw::ToolError) -> Self {
        match error {
            fw::ToolError::Indeterminate(message) => Self::Indeterminate(message),
            fw::ToolError::Failed(message) => Self::Failed(message),
        }
    }
}

/// One materialized MCP lease for the servers declared by a capability pack.
///
/// Discovery, authorization, schema validation and execution all run against
/// this single lease: the tool identity that was validated is exactly the one
/// that is called, and the materialized tool set cannot change in between
/// (R2-P1-4). Callers must always finish with [`SurfaceMcpSession::close`].
pub(crate) struct SurfaceMcpSession {
    tools: Vec<SurfaceMcpTool>,
    executors: Vec<std::sync::Arc<dyn fw::Tool>>,
    leases: Vec<fw::ToolLease>,
}

impl SurfaceMcpSession {
    fn from_leases(leases: Vec<fw::ToolLease>) -> Self {
        let mut tools = Vec::new();
        let mut executors = Vec::new();
        for lease in &leases {
            for binding in &lease.tools {
                tools.push(SurfaceMcpTool {
                    call_name: binding.descriptor.call_name.clone(),
                    tool_id: binding.descriptor.id.clone(),
                    description: binding.descriptor.description.clone(),
                    input_schema: binding.descriptor.input_schema.clone(),
                });
                executors.push(binding.executor.clone());
            }
        }
        Self {
            tools,
            executors,
            leases,
        }
    }

    pub(crate) fn tools(&self) -> &[SurfaceMcpTool] {
        &self.tools
    }

    /// Resolve a requested name against this single materialized lease using
    /// exact identities only: the runtime call name (`mcp_<server>_<tool>`),
    /// the `tron.<call_name>` tool id, or the descriptor id. No suffix
    /// heuristics: `get_item` can never be authorized as `item`.
    pub(crate) fn find(&self, requested: &str) -> Option<usize> {
        let requested = requested.trim();
        if requested.is_empty() {
            return None;
        }
        self.tools
            .iter()
            .position(|tool| surface_mcp_tool_matches(tool, requested))
    }

    pub(crate) fn tool(&self, index: usize) -> Option<&SurfaceMcpTool> {
        self.tools.get(index)
    }

    pub(crate) async fn invoke(
        &mut self,
        index: usize,
        arguments: Value,
        run: &fw::RunContext,
    ) -> Result<fw::ToolOutput, SurfaceMcpInvokeError> {
        let Some(executor) = self.executors.get(index).cloned() else {
            return Err(SurfaceMcpInvokeError::Failed(
                "MCP surface tool is unavailable".into(),
            ));
        };
        fw::Tool::call(executor.as_ref(), arguments, run)
            .await
            .map_err(SurfaceMcpInvokeError::from)
    }

    pub(crate) async fn close(mut self) {
        for lease in &mut self.leases {
            lease.close(Duration::from_secs(5)).await;
        }
    }
}

/// Exact surface MCP name matching: the runtime call name
/// (`mcp_<server>_<tool>`), the `tron.<call_name>` tool id, or the descriptor
/// id. The old `_<requested>` suffix heuristic is intentionally gone: with
/// servers exposing both `get_item` and `item` it authorized one tool and
/// executed another.
fn surface_mcp_tool_matches(tool: &SurfaceMcpTool, requested: &str) -> bool {
    tool.call_name == requested
        || tool.tool_id == requested
        || format!("tron.{}", tool.call_name) == requested
}

/// Identity available while MCP connections for one run are materialized.
#[derive(Clone)]
pub(crate) struct McpRuntimeEventIdentity {
    pub run_code: String,
    pub conversation_code: Option<String>,
    pub workspace_code: String,
    pub user_code: Option<String>,
    /// Interactive chat run: may declare elicitation and show dynamic forms.
    pub interactive: bool,
    pub event_bus: Option<crate::shared::event_bus::EventBusHandle>,
    /// Health-check connection: never uses the headless fallback URL and never
    /// declares elicitation.
    pub health_check: bool,
    /// Locale used for user-visible diagnostics (health messages, warnings).
    pub locale: String,
}

/// Discovery summary recorded by a health check.
pub(super) struct VerifiedMcpDiscovery {
    pub protocol_version: Option<String>,
    pub skills_preview: Option<Value>,
}

fn runtime_tool_name(server_code: &str, remote_tool_name: &str) -> String {
    let mut name = String::from("mcp_");
    for byte in server_code
        .as_bytes()
        .iter()
        .chain(std::iter::once(&b'_'))
        .chain(remote_tool_name.as_bytes())
    {
        if byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-' {
            name.push(*byte as char);
        } else {
            name.push('_');
        }
    }
    name
}

fn payload_scopes(server: &PlatformMcpServerRecord) -> Vec<String> {
    server
        .auth_payload
        .as_ref()
        .and_then(|payload| payload.get("scopes"))
        .and_then(Value::as_array)
        .map(|scopes| {
            scopes
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|scope| !scope.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// Pick the account the run should use when a readiness check reported Ready.
///
/// Readiness accepts any connected account that covers the required scopes;
/// the runtime credential broker must select that same account (preferring
/// the default), otherwise a partial default account could shadow another
/// fully-authorized account and make an apparently Ready server fail at run
/// time. Returns `None` only for a transient/racing state, in which case the
/// legacy broker selection still applies.
fn ready_account_code(
    accounts: &[crate::application::external_account::ExternalAccountView],
    account_kind: &str,
    provider_id: Option<&str>,
    required_scopes: &[String],
) -> Option<String> {
    accounts
        .iter()
        .filter(|account| {
            account.status
                == crate::domain::external_account::ExternalAccountStatus::Connected
                && account.account_kind == account_kind
                && provider_id.is_none_or(|id| account.provider_id == id)
                && required_scopes.iter().all(|scope| {
                    account
                        .granted_scopes
                        .iter()
                        .any(|granted| granted == scope)
                })
        })
        .min_by_key(|account| (!account.is_default, account.created_at))
        .map(|account| account.account_code.clone())
}

fn payload_account_kind(server: &PlatformMcpServerRecord) -> Option<String> {
    server
        .auth_payload
        .as_ref()
        .and_then(|payload| payload.get("accountKind"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|kind| !kind.is_empty())
        .map(str::to_owned)
}

fn payload_string(server: &PlatformMcpServerRecord, key: &str) -> Option<String> {
    server
        .auth_payload
        .as_ref()
        .and_then(|payload| payload.get(key))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// Normalizes an absent/unsupported locale to the documented zh-CN default
/// before building user-visible messages in background flows.
fn normalized_locale(locale: &str) -> String {
    let trimmed = locale.trim();
    if trimmed.is_empty() {
        tron_i18n::DEFAULT_LOCALE.as_str().to_owned()
    } else {
        tron_i18n::Locale::from_raw(trimmed).as_str().to_owned()
    }
}

fn readiness_provider_label(
    provider_name: Option<&str>,
    provider_id: Option<&str>,
    account_kind: Option<&str>,
) -> String {
    provider_name
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or_else(|| provider_id.map(str::trim).filter(|value| !value.is_empty()))
        .or_else(|| account_kind.map(str::trim).filter(|value| !value.is_empty()))
        .unwrap_or("MCP")
        .to_owned()
}

fn readiness_message(
    status: McpAuthReadinessStatus,
    provider_label: &str,
    missing_scopes: &[String],
    detail: &str,
    mcp_oauth: bool,
    locale: &str,
) -> String {
    match status {
        McpAuthReadinessStatus::Ready => String::new(),
        McpAuthReadinessStatus::OAuthClientRequired if mcp_oauth => tron_i18n::t!(
            "tron.mcp.readiness.mcp_oauth.oauth_client_required",
            locale = locale,
            provider = provider_label
        ),
        McpAuthReadinessStatus::OAuthClientRequired => tron_i18n::t!(
            "tron.mcp.readiness.oauth_client_required",
            locale = locale,
            provider = provider_label
        ),
        McpAuthReadinessStatus::AccountNotConnected if mcp_oauth => tron_i18n::t!(
            "tron.mcp.readiness.mcp_oauth.account_not_connected",
            locale = locale,
            provider = provider_label
        ),
        McpAuthReadinessStatus::AccountNotConnected => tron_i18n::t!(
            "tron.mcp.readiness.account_not_connected",
            locale = locale,
            provider = provider_label
        ),
        McpAuthReadinessStatus::MissingScopes if mcp_oauth => tron_i18n::t!(
            "tron.mcp.readiness.mcp_oauth.missing_scopes",
            locale = locale,
            provider = provider_label,
            scopes = missing_scopes.join(", ").as_str()
        ),
        McpAuthReadinessStatus::MissingScopes => tron_i18n::t!(
            "tron.mcp.readiness.missing_scopes",
            locale = locale,
            provider = provider_label,
            scopes = missing_scopes.join(", ").as_str()
        ),
        McpAuthReadinessStatus::ReauthRequired if mcp_oauth => tron_i18n::t!(
            "tron.mcp.readiness.mcp_oauth.reauth_required",
            locale = locale,
            provider = provider_label
        ),
        McpAuthReadinessStatus::ReauthRequired => tron_i18n::t!(
            "tron.mcp.readiness.reauth_required",
            locale = locale,
            provider = provider_label
        ),
        McpAuthReadinessStatus::CredentialsMissing => tron_i18n::t!(
            "tron.mcp.readiness.credentials_missing",
            locale = locale,
            detail = detail
        ),
    }
}

fn readiness_ready(
    account_kind: Option<String>,
    provider_id: Option<String>,
    provider_name: Option<String>,
) -> McpAuthReadiness {
    McpAuthReadiness {
        status: McpAuthReadinessStatus::Ready,
        ready: true,
        message: None,
        account_kind,
        provider_id,
        provider_name,
        missing_scopes: Vec::new(),
        action_href: None,
    }
}

/// Deep link for one not-ready server, chosen by status and auth kind:
/// missing credential variables → Variables page, MCP OAuth → this server's
/// detail page, other account-backed servers → External Accounts.
fn readiness_action_href(
    server: &PlatformMcpServerRecord,
    status: McpAuthReadinessStatus,
) -> Option<String> {
    if status == McpAuthReadinessStatus::Ready {
        return None;
    }
    if status == McpAuthReadinessStatus::CredentialsMissing {
        return Some(McpAuthReadiness::VARIABLES_HREF.to_owned());
    }
    if server.auth_kind == McpServerAuthKind::McpOAuth {
        return Some(format!(
            "{}{}",
            McpAuthReadiness::MCP_SERVER_DETAIL_HREF_PREFIX,
            encode_query_component(server.server_code.trim())
        ));
    }
    Some(McpAuthReadiness::EXTERNAL_ACCOUNTS_HREF.to_owned())
}

/// Percent-encodes a query parameter value (unreserved RFC 3986 characters are
/// kept verbatim, everything else becomes uppercase `%XX`).
fn encode_query_component(value: &str) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

struct ReadinessNotReady<'a> {
    server: &'a PlatformMcpServerRecord,
    status: McpAuthReadinessStatus,
    account_kind: Option<String>,
    provider_id: Option<String>,
    provider_name: Option<String>,
    missing_scopes: Vec<String>,
    detail: Option<&'a str>,
    locale: &'a str,
}

fn readiness_not_ready(input: ReadinessNotReady<'_>) -> McpAuthReadiness {
    let ReadinessNotReady {
        server,
        status,
        account_kind,
        provider_id,
        provider_name,
        missing_scopes,
        detail,
        locale,
    } = input;
    let label = readiness_provider_label(
        provider_name.as_deref(),
        provider_id.as_deref(),
        account_kind.as_deref(),
    );
    let message = readiness_message(
        status,
        &label,
        &missing_scopes,
        detail.unwrap_or(""),
        server.auth_kind == McpServerAuthKind::McpOAuth,
        locale,
    );
    McpAuthReadiness::not_ready(
        status,
        message,
        account_kind,
        provider_id,
        provider_name,
        missing_scopes,
        readiness_action_href(server, status),
    )
}

fn readiness_from_account(
    server: &PlatformMcpServerRecord,
    readiness: ExternalAccountReadiness,
    fallback_provider_id: Option<String>,
    fallback_provider_name: Option<String>,
    locale: &str,
) -> McpAuthReadiness {
    let account_kind = Some(readiness.account_kind.clone()).filter(|kind| !kind.is_empty());
    let provider_id = readiness.provider_id.clone().or(fallback_provider_id);
    let provider_name = readiness.provider_name.clone().or(fallback_provider_name);
    match readiness.status {
        ExternalAccountReadinessStatus::Ready => {
            readiness_ready(account_kind, provider_id, provider_name)
        }
        ExternalAccountReadinessStatus::OAuthClientRequired => {
            readiness_not_ready(ReadinessNotReady {
                server,
                status: McpAuthReadinessStatus::OAuthClientRequired,
                account_kind,
                provider_id,
                provider_name,
                missing_scopes: Vec::new(),
                detail: None,
                locale,
            })
        }
        ExternalAccountReadinessStatus::AccountNotConnected => {
            readiness_not_ready(ReadinessNotReady {
                server,
                status: McpAuthReadinessStatus::AccountNotConnected,
                account_kind,
                provider_id,
                provider_name,
                missing_scopes: Vec::new(),
                detail: None,
                locale,
            })
        }
        ExternalAccountReadinessStatus::MissingScopes => {
            readiness_not_ready(ReadinessNotReady {
                server,
                status: McpAuthReadinessStatus::MissingScopes,
                account_kind,
                provider_id,
                provider_name,
                missing_scopes: readiness.missing_scopes.clone(),
                detail: None,
                locale,
            })
        }
        ExternalAccountReadinessStatus::ReauthRequired => {
            readiness_not_ready(ReadinessNotReady {
                server,
                status: McpAuthReadinessStatus::ReauthRequired,
                account_kind,
                provider_id,
                provider_name,
                missing_scopes: Vec::new(),
                detail: None,
                locale,
            })
        }
    }
}

impl McpService {
    fn readiness_variable_values(
        &self,
        workspace_code: Option<&str>,
    ) -> HashMap<String, String> {
        let workspace = workspace_code
            .map(str::trim)
            .filter(|code| {
                !code.is_empty()
                    && *code != crate::domain::external_account::PLATFORM_WORKSPACE_CODE
            });
        let variables = match workspace {
            Some(code) => self.variables.runtime_variables(code),
            None => self.variables.platform_runtime_variables(),
        };
        variables
            .unwrap_or_default()
            .into_iter()
            .map(|variable| (variable.key, variable.value))
            .collect()
    }

    /// Names of credential variables the server references that have no value
    /// in the current scope. `None` when every reference resolves.
    fn missing_credential_detail(
        &self,
        server: &PlatformMcpServerRecord,
        workspace_code: Option<&str>,
    ) -> Option<String> {
        let values = self.readiness_variable_values(workspace_code);
        let has_value = |reference: &str| {
            values
                .get(reference)
                .is_some_and(|value| !value.trim().is_empty())
        };
        let mut missing: Vec<String> = Vec::new();
        let mut push = |reference: &str| {
            if !missing.iter().any(|item| item == reference) {
                missing.push(reference.to_owned());
            }
        };
        if server.auth_kind == McpServerAuthKind::BearerStatic {
            match payload_string(server, "tokenRef") {
                Some(token_ref) => {
                    if !has_value(&token_ref) {
                        push(&token_ref);
                    }
                }
                None => push("tokenRef"),
            }
        }
        if server.auth_kind == McpServerAuthKind::McpOAuth
            && let Some(reference) = payload_string(server, "preconfiguredClientSecretRef")
            && !has_value(&reference)
        {
            push(&reference);
        }
        for reference in server.headers_variable_refs.values() {
            if !has_value(reference) {
                push(reference);
            }
        }
        for reference in server.env_variable_refs.values() {
            if !has_value(reference) {
                push(reference);
            }
        }
        (!missing.is_empty()).then(|| missing.join(", "))
    }

    /// Pure local authentication readiness of one MCP server.
    ///
    /// Covers every [`McpServerAuthKind`] and never opens a connection,
    /// refreshes a token, or writes health state. `workspace_code` only selects
    /// the account/variable lookup scope (`None` → platform scope).
    pub async fn evaluate_auth_readiness(
        &self,
        server: &PlatformMcpServerRecord,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
        locale: &str,
    ) -> McpAuthReadiness {
        let normalized = normalized_locale(locale);
        let locale = normalized.as_str();
        let account_kind = payload_account_kind(server);
        // A referenced credential variable with no value blocks every auth
        // kind; surface it before any account/provider lookup.
        if let Some(detail) = self.missing_credential_detail(server, workspace_code) {
            let provider_id = (server.auth_kind == McpServerAuthKind::McpOAuth)
                .then(|| mcp_oauth_provider_id(&server.server_code));
            let provider_name =
                (server.auth_kind == McpServerAuthKind::McpOAuth).then(|| server.name.clone());
            return readiness_not_ready(ReadinessNotReady {
                server,
                status: McpAuthReadinessStatus::CredentialsMissing,
                account_kind,
                provider_id,
                provider_name,
                missing_scopes: Vec::new(),
                detail: Some(detail.as_str()),
                locale,
            });
        }
        match server.auth_kind {
            McpServerAuthKind::None | McpServerAuthKind::BearerStatic => McpAuthReadiness::ready(),
            McpServerAuthKind::ExternalAccount => {
                let Some(account_kind) = account_kind else {
                    return readiness_not_ready(ReadinessNotReady {
                        server,
                        status: McpAuthReadinessStatus::CredentialsMissing,
                        account_kind: None,
                        provider_id: None,
                        provider_name: None,
                        missing_scopes: Vec::new(),
                        detail: Some("accountKind"),
                        locale,
                    });
                };
                let Ok(service) = self.external_accounts() else {
                    return readiness_not_ready(ReadinessNotReady {
                        server,
                        status: McpAuthReadinessStatus::AccountNotConnected,
                        account_kind: Some(account_kind),
                        provider_id: None,
                        provider_name: None,
                        missing_scopes: Vec::new(),
                        detail: None,
                        locale,
                    });
                };
                let scopes = payload_scopes(server);
                let readiness = service
                    .evaluate_account_readiness(
                        user_code.unwrap_or_default(),
                        workspace_code.unwrap_or_default(),
                        &account_kind,
                        None,
                        &scopes,
                    )
                    .await;
                readiness_from_account(server, readiness, None, None, locale)
            }
            McpServerAuthKind::McpOAuth => {
                let provider_id = mcp_oauth_provider_id(&server.server_code);
                let account_kind_value = MCP_OAUTH_ACCOUNT_KIND.to_owned();
                // Without persisted discovery output there is no OAuth client
                // contract or connected account yet: the user still has to
                // authorize this server.
                let discovered = server
                    .auth_payload
                    .as_ref()
                    .is_some_and(|payload| payload.get("oauth").is_some());
                if !discovered {
                    return readiness_not_ready(ReadinessNotReady {
                        server,
                        status: McpAuthReadinessStatus::AccountNotConnected,
                        account_kind: Some(account_kind_value),
                        provider_id: Some(provider_id),
                        provider_name: Some(server.name.clone()),
                        missing_scopes: Vec::new(),
                        detail: None,
                        locale,
                    });
                }
                let Ok(service) = self.external_accounts() else {
                    return readiness_not_ready(ReadinessNotReady {
                        server,
                        status: McpAuthReadinessStatus::AccountNotConnected,
                        account_kind: Some(account_kind_value),
                        provider_id: Some(provider_id),
                        provider_name: Some(server.name.clone()),
                        missing_scopes: Vec::new(),
                        detail: None,
                        locale,
                    });
                };
                let scopes = payload_scopes(server);
                let readiness = service
                    .evaluate_account_readiness(
                        user_code.unwrap_or_default(),
                        workspace_code.unwrap_or_default(),
                        MCP_OAUTH_ACCOUNT_KIND,
                        Some(&provider_id),
                        &scopes,
                    )
                    .await;
                readiness_from_account(
                    server,
                    readiness,
                    Some(provider_id),
                    Some(server.name.clone()),
                    locale,
                )
            }
        }
    }
}

fn skills_preview(server_code: &str, skills: &[McpSkill]) -> Value {
    Value::Array(
        skills
            .iter()
            .map(|skill| {
                json!({
                    "name": skill.name,
                    "description": skill.description,
                    "uri": skill.uri,
                    "sha256": skill.digest,
                    "size": skill.size,
                    "namespace": McpSkillProvider::namespaced_name(server_code, &skill.name),
                })
            })
            .collect(),
    )
}

impl McpService {
    pub fn resolve_runtime_server_codes(
        &self,
        workspace_code: &str,
        access_mode: McpAccessMode,
        selected_server_codes: &[String],
        agent_code: &str,
    ) -> Result<Vec<String>, McpError> {
        Ok(self
            .resolve_runtime_servers(workspace_code, access_mode, selected_server_codes, Some(agent_code))?
            .into_iter()
            .map(|server| server.server_code)
            .collect())
    }

    /// Resolves the current provider/account identity for one server's auth
    /// binding, used by elicitation/step-up events.
    async fn server_auth_identity(&self, server: &PlatformMcpServerRecord) -> (String, String) {
        match server.auth_kind {
            McpServerAuthKind::ExternalAccount => {
                let account_kind = payload_account_kind(server).unwrap_or_default();
                let provider_id = match self.external_accounts() {
                    Ok(service) if !account_kind.is_empty() => service
                        .provider_id_for_account_kind(&account_kind)
                        .await
                        .unwrap_or_else(|| account_kind.clone()),
                    _ => account_kind.clone(),
                };
                (provider_id, account_kind)
            }
            McpServerAuthKind::McpOAuth => (
                mcp_oauth_provider_id(&server.server_code),
                MCP_OAUTH_ACCOUNT_KIND.to_owned(),
            ),
            _ => (String::new(), String::new()),
        }
    }

    async fn runtime_auth_provider(
        &self,
        server: &PlatformMcpServerRecord,
        runtime: &McpRuntimeEventIdentity,
    ) -> Result<Option<Arc<dyn McpHttpAuthProvider>>, McpError> {
        // Background/automation runs carry no request user; fall back to the
        // application-bound profile owner so their connected accounts still
        // load. Explicit runtime owners always win.
        let Some(user_code) = self.resolve_owner(runtime.user_code.as_deref()) else {
            return Ok(None);
        };
        let user_code = user_code.as_str();
        match server.auth_kind {
            McpServerAuthKind::None | McpServerAuthKind::BearerStatic => Ok(None),
            McpServerAuthKind::ExternalAccount => {
                let account_kind =
                    payload_account_kind(server).ok_or(McpError::InvalidServerDefinition)?;
                let service = self.external_accounts()?;
                let scopes = payload_scopes(server);
                let accounts = service
                    .list_accounts(user_code, &runtime.workspace_code)
                    .await
                    .unwrap_or_default();
                let account_code =
                    ready_account_code(&accounts, &account_kind, None, &scopes);
                Ok(Some(Arc::new(BrokerMcpAuthProvider::new(
                    service,
                    Some(user_code.to_owned()),
                    runtime.workspace_code.clone(),
                    account_kind,
                    account_code,
                    scopes,
                    None,
                ))))
            }
            McpServerAuthKind::McpOAuth => {
                let service = self.external_accounts()?;
                // Accounts are keyed by provider id; select this server's
                // connected account explicitly so another MCP OAuth connection
                // is never used by mistake. Use the satisfied-scope account
                // rather than blindly the default one, matching readiness.
                let provider_id = mcp_oauth_provider_id(&server.server_code);
                let scopes = payload_scopes(server);
                let accounts = service
                    .list_accounts(user_code, &runtime.workspace_code)
                    .await
                    .unwrap_or_default();
                let Some(account_code) = ready_account_code(
                    &accounts,
                    MCP_OAUTH_ACCOUNT_KIND,
                    Some(&provider_id),
                    &scopes,
                ) else {
                    // No connected account yet: let the server issue its
                    // 401/403 challenge so the run can surface step-up auth.
                    return Ok(None);
                };
                Ok(Some(Arc::new(BrokerMcpAuthProvider::new(
                    service,
                    Some(user_code.to_owned()),
                    runtime.workspace_code.clone(),
                    MCP_OAUTH_ACCOUNT_KIND.to_owned(),
                    Some(account_code),
                    scopes,
                    Some(server.url.clone()),
                ))))
            }
        }
    }

    /// Builds the MCP connection config for either a run or a health check.
    async fn connection_config(
        &self,
        server: &PlatformMcpServerRecord,
        variable_values: &HashMap<String, String>,
        runtime: &McpRuntimeEventIdentity,
    ) -> Result<McpConfig, McpError> {
        let resolved_variables = Some(variable_values);
        let auth_provider = self.runtime_auth_provider(server, runtime).await?;
        let headless = !runtime.interactive && !runtime.health_check;
        let transport = match server.transport_kind {
            McpServerTransportKind::Stdio => McpTransport::Stdio {
                program: server.command.clone().into(),
                args: server.args.clone(),
                env: crate::application::mcp::service::validation::resolve_stdio_env(
                    server,
                    resolved_variables,
                )?
                .into_iter()
                .collect(),
                current_dir: server.working_directory.clone().map(Into::into),
                inherit_env: true,
            },
            McpServerTransportKind::StreamableHttp => McpTransport::StreamableHttp {
                url: server.url.clone(),
                headers: crate::application::mcp::service::validation::resolve_http_headers(
                    server,
                    resolved_variables,
                )?
                .into_iter()
                .map(|(key, value)| {
                    Ok((
                        key.parse().map_err(mcp_error)?,
                        value.parse().map_err(mcp_error)?,
                    ))
                })
                .collect::<Result<_, McpError>>()?,
                auth_provider,
            },
        };
        let namespace = runtime_namespace(&server.server_code);
        let mut config = McpConfig::new(namespace, transport);
        config.stdio_framing = McpStdioFraming::Auto;
        // 30s covers TLS + a remote MCP `initialize` handshake; 12s was still
        // too tight for slow hosted servers, and legacy-protocol servers may
        // take longer to negotiate their older protocol version.
        config.connect_timeout = MCP_CONNECT_TIMEOUT;
        // The MCP client now counts *active request time only*: while an
        // in-flight elicitation is pending, `InFlightElicitations::wait_timeout`
        // pauses this deadline and resumes the remaining allowance after the
        // answer, so a user's form/URL interaction cannot be killed by a
        // request timeout. 60s is active-time allowance for the tool itself.
        config.request_timeout = Duration::from_secs(60);
        // Each prompt is bounded by the hub's pending TTL (600s); the MCP
        // client gets a small grace margin so expiry is recorded as `Expired`
        // rather than racing into `Cancelled`.
        config.elicitation_timeout = MCP_ELICITATION_TTL + MCP_ELICITATION_CLIENT_TIMEOUT_GRACE;
        config.headless = headless;
        // `disabled` never falls back even for an unattended run; `auto` and
        // `fallback_on_headless` use the declared fallback while headless.
        config.fallback_url = if server.elicitation_mode == ServerElicitationMode::Disabled {
            None
        } else {
            server.fallback_url.clone()
        };
        config.skills_enabled = server.skills_enabled;
        // Durable `Interaction` mode only records the pending prompt: the
        // Framework react loop does not replay the original `tools/call` after
        // an Input answer (see `apply_resume` -> `InteractionKind::Input` in
        // eliteforge-agent-official-plugin-react/src/engine.rs), so the remote
        // MRTR round could never complete. Tron therefore runs 2026-07-28
        // rounds through the same elicitation hub as 2025-11-25 in-flight
        // prompts. The host-side `resume_mrtr_interaction` bridge below keeps
        // the durable path working up to the missing replay step if a caller
        // selects `McpMrtrMode::Interaction`.
        config.mrtr_mode = McpMrtrMode::InFlight;
        // Interactive runs with elicitation enabled expose a hub-backed handler;
        // headless runs and health checks never declare elicitation capability.
        if runtime.interactive
            && !runtime.health_check
            && server.elicitation_mode != ServerElicitationMode::Disabled
            && let Some(event_bus) = runtime.event_bus.clone()
        {
            let (provider_id, account_kind) = self.server_auth_identity(server).await;
            config.elicitation = Some(Arc::new(HubMcpElicitationHandler {
                hub: self.elicitation.clone(),
                event_bus,
                runtime: runtime.clone(),
                server_code: server.server_code.clone(),
                server_name: server.name.clone(),
                provider_id,
                account_kind,
                ttl_seconds: MCP_ELICITATION_TTL.as_secs(),
            }));
        }
        Ok(config)
    }

    pub(crate) async fn materialize_runtime_tools(
        &self,
        runtime: &McpRuntimeEventIdentity,
        access_mode: McpAccessMode,
        selected_server_codes: &[String],
        variable_values: &HashMap<String, String>,
        registry: &ToolRegistry,
        agent_code: &str,
    ) -> Result<RuntimeToolMaterialization, McpError> {
        let mut tools = Vec::new();
        let mut descriptors = Vec::new();
        let mut warnings = Vec::new();
        let mut skill_providers = fw::RunSkillProviders::new();
        let mut dynamic_skill_names = Vec::new();
        let mut pack_owners: HashMap<String, String> = HashMap::new();
        let mut categories: HashMap<String, fw::ToolCategory> = HashMap::new();
        let runtime_locale = normalized_locale(&runtime.locale);
        let runtime_locale = runtime_locale.as_str();
        // Background/automation runs have no request user; fall back to the
        // bound profile owner so connected-account MCP servers still gate and
        // materialize exactly like interactive runs.
        let runtime_owner = self.resolve_owner(runtime.user_code.as_deref());
        let servers = self.resolve_runtime_servers(
            &runtime.workspace_code,
            access_mode,
            selected_server_codes,
            Some(agent_code),
        )?;

        enum ServerMaterializationOutcome {
            NotReady(String),
            Failed(String),
            Ready(
                Box<(
                    McpClient,
                    Vec<fw::ToolBinding>,
                    Result<McpSkillCatalog, PluginMcpError>,
                )>,
            ),
        }

        // Gate and discover all selected MCP servers concurrently so one slow
        // or unreachable server cannot stall the rest before the run starts.
        // Results are applied below in the original server order.
        let discovered_outcomes = futures_util::future::join_all(servers.iter().map(|server| {
            let service = self.clone();
            let runtime_owner = runtime_owner.clone();
            async move {
                // Local, side-effect-free readiness gate BEFORE `connection_config`:
                // an unconnected/missing-scope server must never be contacted, must
                // not register tools or skills, and must not be marked UNHEALTHY —
                // an unconfigured account is not an unhealthy server.
                let readiness = service
                    .evaluate_auth_readiness(
                        server,
                        runtime_owner.as_deref(),
                        Some(&runtime.workspace_code),
                        runtime_locale,
                    )
                    .await;
                if !readiness.ready {
                    let detail = readiness.message.clone().unwrap_or_default();
                    tracing::info!(
                        server_code = %server.server_code,
                        readiness = readiness.status.as_str(),
                        "MCP server skipped: authentication is not ready"
                    );
                    return ServerMaterializationOutcome::NotReady(detail);
                }
                // Connection/discovery is a heap-bounded seam: keep the handshake
                // future off this materialization state machine.
                match Box::pin(service.discover_server_runtime(server, variable_values, runtime))
                    .await
                {
                    Ok(value) => ServerMaterializationOutcome::Ready(Box::new(value)),
                    Err(error) => {
                        let detail = runtime_error_message(&error);
                        let message = service
                            .google_mcp_diagnostic(server, runtime)
                            .await
                            .unwrap_or(detail);
                        ServerMaterializationOutcome::Failed(message)
                    }
                }
            }
        }))
        .await;

        let mut outcomes = discovered_outcomes.into_iter();
        for server in servers {
            let Some(outcome) = outcomes.next() else {
                break;
            };
            let (client, bindings, skills) = match outcome {
                ServerMaterializationOutcome::NotReady(detail) => {
                    if runtime.interactive {
                        warnings.push(runtime_readiness_warning(
                            &server,
                            &detail,
                            runtime_locale,
                        ));
                    }
                    continue;
                }
                ServerMaterializationOutcome::Failed(message) => {
                    self.record_runtime_health(&server.server_code, Some(message.clone()));
                    warnings.push(runtime_warning(&server, &message));
                    continue;
                }
                ServerMaterializationOutcome::Ready(value) => *value,
            };
            self.record_runtime_health(&server.server_code, None);
            let protocol_version = client.protocol_version();
            let mut preview = None;
            match skills {
                Ok(catalog) => {
                    if !catalog.skills.is_empty() {
                        preview = Some(skills_preview(&server.server_code, &catalog.skills));
                        let provider = McpSkillProvider::new(
                            server.server_code.clone(),
                            client.clone(),
                            catalog.skills.clone(),
                        );
                        dynamic_skill_names.extend(provider.namespaced_names());
                        skill_providers.push(
                            format!("mcp.{}", server.server_code),
                            Arc::new(provider),
                        );
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        server_code = %server.server_code,
                        error = %error,
                        "MCP skills discovery failed; continuing without its skills"
                    );
                }
            }
            self.record_runtime_discovery(&server.server_code, protocol_version, preview);
            // Capability-pack-owned MCP tools keep their pack provenance and
            // `pack.<id>` category so dedicated pack agents configured with
            // `SelectedCategories(["pack.<id>"])` retain their own MCP tools
            // (and isolation can recognize the ownership).
            let pack_owner = self
                .capability_resource(&server.server_code)
                .map(|owner| owner.pack_id);
            let pack_domain = pack_owner.as_deref().map(|pack_id| format!("pack.{pack_id}"));
            let pack_category = pack_owner.as_deref().map(pack_tool_category);
            let mut public_bindings = Vec::new();
            for mut binding in bindings {
                // Resource operations use their public call name and executor too.
                let remote_name = binding
                    .descriptor
                    .id
                    .splitn(3, '/')
                    .nth(2)
                    .unwrap_or(&binding.descriptor.call_name)
                    .to_owned();
                let tool_name = runtime_tool_name(&server.server_code, &remote_name);
                if tools
                    .iter()
                    .any(|tool: &EffectiveTool| tool.tool_name == tool_name)
                {
                    client.cancel();
                    return Err(McpError::RuntimeDiscoveryFailed(
                        "MCP names collide after host mapping".into(),
                    ));
                }
                let category = pack_category
                    .clone()
                    .unwrap_or_else(|| crate::application::agent::builtin_category("tron.platform"));
                let domain_code = pack_domain
                    .clone()
                    .unwrap_or_else(|| format!("mcp.{}", server.server_code));
                tools.push(EffectiveTool {
                    tool_name: tool_name.clone(),
                    domain_code: Some(domain_code.clone()),
                    description: binding.descriptor.description.clone(),
                    input_schema: binding.descriptor.input_schema.clone(),
                    skill_name: None,
                    required_variable_keys: required_variable_keys(&server),
                });
                if let Some(pack_id) = &pack_owner {
                    pack_owners.insert(tool_name.clone(), pack_id.clone());
                }
                categories.insert(tool_name.clone(), category.clone());
                binding.domain_code = Some(domain_code);
                binding.category = Some(category);
                binding.source.pack_id = pack_owner.clone();
                binding.descriptor.id = format!("tron.{tool_name}");
                binding.descriptor.call_name = tool_name;
                if let (Some(resources), Some(owner)) = (
                    self.capabilities.get(),
                    self.capability_resource(&server.server_code),
                ) {
                    resources
                        .register(&[crate::application::capability::CapabilityResource {
                            pack_id: owner.pack_id,
                            kind: crate::application::capability::CapabilityResourceKind::Tool,
                            code: binding.descriptor.id.clone(),
                            available: owner.available,
                        }])
                        .map_err(McpError::RuntimeDiscoveryFailed)?;
                }

                binding.executor = std::sync::Arc::new(CurrentMcpTool {
                    inner: binding.executor,
                    service: self.clone(),
                    server: server.server_code.clone(),
                    tool: remote_name,
                    runtime: runtime.clone(),
                });
                descriptors.push(binding.descriptor.clone());
                public_bindings.push(binding);
            }
            let client_handle = Arc::new(client);
            self.register_runtime_client(
                &server.server_code,
                Arc::downgrade(&client_handle),
            );
            let cancel_client = client_handle.clone();
            let close = client_handle;
            registry.register_framework_lease(
                &runtime.run_code,
                fw::ToolLease::new(public_bindings)
                    .with_cleanup(move || {
                        cancel_client.cancel();
                    })
                    .with_shutdown(move || async move {
                        close.close().await.map_err(|error| error.to_string())
                    }),
            );
        }
        Ok(RuntimeToolMaterialization {
            tools,
            descriptors,
            skill_providers,
            dynamic_skill_names,
            warnings,
            pack_owners,
            categories,
        })
    }

    /// Connects to one MCP server and discovers its tools and (when enabled)
    /// skills. On a failed discovery the client is closed before returning.
    async fn discover_server_runtime(
        &self,
        server: &PlatformMcpServerRecord,
        variable_values: &HashMap<String, String>,
        runtime: &McpRuntimeEventIdentity,
    ) -> Result<
        (
            McpClient,
            Vec<fw::ToolBinding>,
            Result<McpSkillCatalog, PluginMcpError>,
        ),
        McpError,
    > {
        let config = self
            .connection_config(server, variable_values, runtime)
            .await?;
        let client = McpClient::connect(config).await.map_err(mcp_error)?;
        let cancellation = CancellationToken::new();
        let skills_requested = server.skills_enabled;
        let (bindings, skills) = tokio::join!(
            client.discover(&cancellation),
            async {
                if skills_requested {
                    client.list_skills(&cancellation).await
                } else {
                    Ok(Default::default())
                }
            }
        );
        match bindings {
            Ok(bindings) => Ok((client, bindings, skills)),
            Err(error) => {
                let _ = client.close().await;
                Err(mcp_error(error))
            }
        }
    }
}

/// Category identity for tools contributed by a capability pack without a
/// declared category. Mirrors `host_tool_catalog::pack_default_category`.
fn pack_tool_category(pack_id: &str) -> fw::ToolCategory {
    let mut names = std::collections::BTreeMap::new();
    names.insert("zh-CN".to_owned(), pack_id.to_owned());
    names.insert("en-US".to_owned(), pack_id.to_owned());
    fw::ToolCategory::new(format!("pack.{pack_id}"), names)
}

fn runtime_namespace(server_code: &str) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "tron_{}",
        hex::encode(&Sha256::digest(server_code.as_bytes())[..8])
    )
}

fn mcp_error(error: impl ToString) -> McpError {
    McpError::RuntimeDiscoveryFailed(error.to_string())
}

impl McpService {
    /// Health-check one server: connect, discover tools & skills, and return
    /// the negotiated protocol version plus a read-only skill preview.
    pub(super) async fn verify_connection(
        &self,
        server: &PlatformMcpServerRecord,
        workspace_code: Option<&str>,
        user_code: Option<&str>,
        locale: &str,
    ) -> Result<VerifiedMcpDiscovery, String> {
        let normalized = normalized_locale(locale);
        let locale = normalized.as_str();
        // Local, side-effect-free readiness gate first: never dial the provider
        // (or refresh a token) just to discover that the account/scopes are not
        // ready. `verify_server_definition` already avoids marking such a state
        // UNHEALTHY; this covers any direct caller as well.
        let readiness = self
            .evaluate_auth_readiness(server, user_code, workspace_code, locale)
            .await;
        if !readiness.ready {
            return Err(readiness.message.unwrap_or_else(|| {
                tron_i18n::t!("tron.mcp.readiness.not_ready", locale = locale).into_owned()
            }));
        }
        let resolved_variables = if crate::application::mcp::service::validation::needs_variable_resolution(server) {
            // A verification without a workspace (platform list, pack-enable
            // auto probe) resolves platform variables; a workspace run resolves
            // that workspace's variables (with the platform variables merged by
            // the variable service).
            let workspace = workspace_code.map(str::trim).filter(|code| {
                !code.is_empty()
                    && *code != crate::domain::external_account::PLATFORM_WORKSPACE_CODE
            });
            Some(match workspace {
                Some(code) => self
                    .resolve_workspace_variable_values(code)
                    .map_err(|error| error.to_string())?,
                None => self
                    .variables
                    .platform_runtime_variables()
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .map(|variable| (variable.key, variable.value))
                    .collect(),
            })
        } else {
            None
        };
        let runtime = McpRuntimeEventIdentity {
            run_code: String::new(),
            conversation_code: None,
            workspace_code: workspace_code.unwrap_or_default().to_owned(),
            user_code: user_code.map(str::to_owned),
            interactive: false,
            event_bus: None,
            health_check: true,
            locale: locale.to_owned(),
        };
        let values = resolved_variables.unwrap_or_default();
        let config = self
            .connection_config(server, &values, &runtime)
            .await
            .map_err(|error| error.to_string())?;
        let client = match McpClient::connect(config).await {
            Ok(client) => client,
            Err(error) => {
                let detail = error.to_string();
                return Err(self
                    .google_mcp_diagnostic(server, &runtime)
                    .await
                    .unwrap_or(detail));
            }
        };
        let cancellation = CancellationToken::new();
        let (discovered, skills) = tokio::join!(
            client.discover(&cancellation),
            async {
                if server.skills_enabled {
                    client.list_skills(&cancellation).await
                } else {
                    Ok(Default::default())
                }
            }
        );
        let result = match discovered {
            Ok(_) => Ok(VerifiedMcpDiscovery {
                protocol_version: client.protocol_version(),
                skills_preview: match skills {
                    Ok(catalog) if !catalog.skills.is_empty() => {
                        Some(skills_preview(&server.server_code, &catalog.skills))
                    }
                    Ok(_) => None,
                    Err(error) => {
                        tracing::warn!(
                            server_code = %server.server_code,
                            error = %error,
                            "MCP health check could not read skills"
                        );
                        None
                    }
                },
            })
            .map_err(|error: McpError| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let closed = client.close().await;
        match (result, closed) {
            (Ok(discovery), Ok(())) => Ok(discovery),
            (Ok(_), Err(error)) => Err(self
                .google_mcp_diagnostic(server, &runtime)
                .await
                .unwrap_or_else(|| error.to_string())),
            (Err(error), _) => Err(self
                .google_mcp_diagnostic(server, &runtime)
                .await
                .unwrap_or(error)),
        }
    }
}

fn notice_digest(value: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(&Sha256::digest(value.as_bytes())[..6])
}

fn readiness_notice_prefix(server_code: &str) -> String {
    format!("mcp-readiness:{server_code}:")
}

fn health_notice_prefix(server_code: &str) -> String {
    format!("mcp-health:{server_code}:")
}

fn bounded_notice_text(value: &str) -> String {
    value.chars().take(1500).collect()
}

impl McpService {
    /// Explicit user first, then the profile owner bound by the application
    /// shell (single-profile local mode).
    fn resolve_owner(&self, user_code: Option<&str>) -> Option<String> {
        user_code
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(str::to_owned)
            .or_else(|| self.default_owner.get().cloned())
    }

    fn push_notification(&self, notification: McpNotification) {
        let Some(sink) = self.notifications.get() else {
            tracing::warn!(
                dedup_key = %notification.dedup_key,
                "MCP notification sink is not bound; dropping notice"
            );
            return;
        };
        if let Err(error) = sink.notify(notification) {
            tracing::warn!(%error, "MCP notification delivery failed");
        }
    }

    fn resolve_notifications(&self, prefix: &str) {
        if let Some(sink) = self.notifications.get()
            && let Err(error) = sink.resolve_by_prefix(prefix)
        {
            tracing::warn!(%error, prefix, "MCP notification resolution failed");
        }
    }

    /// Retires the stale readiness guide and health-failure notices of one
    /// server once it has been verified healthy (manual Verify/refresh or the
    /// automatic probe). Manual verify calls this from `service.rs`.
    pub(super) fn clear_health_notifications(&self, server_code: &str) {
        self.resolve_notifications(&readiness_notice_prefix(server_code));
        self.resolve_notifications(&health_notice_prefix(server_code));
    }

    /// Guide notice for an enabled server whose local auth is not ready: keeps
    /// exactly one open notice per server and points at the accounts page.
    fn notify_readiness(
        &self,
        server: &PlatformMcpServerRecord,
        readiness: &McpAuthReadiness,
        locale: &str,
    ) {
        let reason = readiness.message.clone().unwrap_or_else(|| {
            tron_i18n::t!("tron.mcp.readiness.not_ready", locale = locale).into_owned()
        });
        let title = tron_i18n::t!(
            "tron.mcp.notice.readiness.title",
            locale = locale,
            server = server.name.as_str()
        );
        let body = tron_i18n::t!(
            "tron.mcp.notice.readiness.body",
            locale = locale,
            reason = bounded_notice_text(&reason).as_str()
        );
        // Follow the same target as the readiness snapshot itself: Variables
        // for missing credential variables, the MCP server detail page for
        // MCP OAuth, and External Accounts for provider accounts.
        let action_href = readiness
            .action_href
            .clone()
            .filter(|href| !href.trim().is_empty())
            .unwrap_or_else(|| McpAuthReadiness::EXTERNAL_ACCOUNTS_HREF.to_owned());
        let prefix = readiness_notice_prefix(&server.server_code);
        self.resolve_notifications(&prefix);
        self.push_notification(McpNotification {
            dedup_key: format!(
                "{prefix}{}:{}",
                readiness.status.as_str(),
                notice_digest(&reason)
            ),
            title,
            body,
            category: "Mcp".into(),
            target: json!({
                "href": action_href,
                "serverCode": server.server_code,
                "serverName": server.name,
                "status": readiness.status.as_str(),
                "providerId": readiness.provider_id,
            }),
        });
    }

    /// Diagnostic notice for a ready server whose background health probe
    /// failed (Google API disabled, OAuth client not enabled, missing scopes...).
    fn notify_health_failure(
        &self,
        server: &PlatformMcpServerRecord,
        detail: &str,
        locale: &str,
    ) {
        let detail = if detail.trim().is_empty() {
            tron_i18n::t!("tron.mcp.notice.health_failed.unknown_detail", locale = locale)
                .into_owned()
        } else {
            detail.to_owned()
        };
        let title = tron_i18n::t!(
            "tron.mcp.notice.health_failed.title",
            locale = locale,
            server = server.name.as_str()
        );
        let body = tron_i18n::t!(
            "tron.mcp.notice.health_failed.body",
            locale = locale,
            detail = bounded_notice_text(&detail).as_str()
        );
        let prefix = health_notice_prefix(&server.server_code);
        self.resolve_notifications(&prefix);
        self.push_notification(McpNotification {
            dedup_key: format!("{prefix}{}", notice_digest(&detail)),
            title,
            body,
            category: "Mcp".into(),
            target: json!({
                "href": format!(
                    "/settings/mcp-servers/detail?serverCode={}",
                    server.server_code
                ),
                "serverCode": server.server_code,
                "serverName": server.name,
            }),
        });
    }

    /// Shared auto-detection routine for both trigger paths.
    ///
    /// Ready servers are probed in the background and their persisted health
    /// (`HEALTHY` + protocol version + discovered skills preview) is refreshed.
    /// Not-ready servers get a guide notice to `/settings/external-accounts`
    /// and are never probed. Failed probes produce a diagnostic notice.
    async fn evaluate_and_probe_servers(
        &self,
        servers: Vec<PlatformMcpServerRecord>,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
        locale: &str,
        notify: bool,
    ) {
        let normalized = normalized_locale(locale);
        let locale = normalized.as_str();
        let owner = self.resolve_owner(user_code);
        let probe_workspace = workspace_code.map(str::trim).filter(|code| {
            !code.is_empty()
                && *code != crate::domain::external_account::PLATFORM_WORKSPACE_CODE
        });
        for server in servers {
            let readiness = self
                .evaluate_auth_readiness(&server, owner.as_deref(), workspace_code, locale)
                .await;
            if !readiness.ready {
                if notify {
                    self.notify_readiness(&server, &readiness, locale);
                }
                continue;
            }
            let outcome = Box::pin(self.verify_platform_server(
                &server.server_code,
                crate::domain::mcp::VerifyPlatformMcpServerCommand {
                    workspace_code: probe_workspace.map(str::to_owned),
                    definition: None,
                },
                owner.as_deref(),
                locale,
            ))
            .await;
            match outcome {
                Ok(_) => {
                    // The server is healthy and ready: retire stale guide and
                    // failure notices for it.
                    self.clear_health_notifications(&server.server_code);
                }
                Err(error) => {
                    let detail = match error {
                        McpError::VerificationFailed(detail) => detail,
                        other => {
                            tracing::warn!(
                                server_code = %server.server_code,
                                error = %other,
                                "MCP background health check failed unexpectedly"
                            );
                            String::new()
                        }
                    };
                    if notify {
                        self.notify_health_failure(&server, &detail, locale);
                    }
                }
            }
        }
    }

    /// Periodic/startup sweep: silently refresh the persisted health of every
    /// enabled server. Disabled servers are not contacted; notifications are
    /// left untouched because the guide/failure notices are driven by explicit
    /// triggers (account authorization, capability-pack enable, manual verify).
    pub async fn auto_verify_enabled_servers(
        &self,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
        locale: &str,
    ) {
        let servers = match self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()
        {
            Ok(servers) => servers,
            Err(error) => {
                tracing::warn!(%error, "MCP health sweep could not list servers");
                return;
            }
        };
        let enabled: Vec<PlatformMcpServerRecord> = servers
            .into_iter()
            .filter(|server| server.enabled && self.capability_available(&server.server_code))
            .collect();
        if enabled.is_empty() {
            return;
        }
        self.evaluate_and_probe_servers(enabled, user_code, workspace_code, locale, false)
            .await;
    }

    /// Re-check one enabled server off the request path after it was created,
    /// updated or enabled.
    pub async fn auto_verify_server(
        &self,
        server_code: &str,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
        locale: &str,
    ) {
        let server = match self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .get_platform_server(server_code.trim())
        {
            Ok(Some(server)) => server,
            Ok(None) => return,
            Err(error) => {
                tracing::warn!(%error, server_code, "MCP auto verify could not read server");
                return;
            }
        };
        if !server.enabled || !self.capability_available(&server.server_code) {
            return;
        }
        self.evaluate_and_probe_servers(vec![server], user_code, workspace_code, locale, true)
            .await;
    }

    /// Fire-and-forget probe used by HTTP mutations (create/update/enable).
    /// The response returns immediately; the persisted health is refreshed in
    /// the background, matching the existing OAuth-callback and pack-enable
    /// hooks.
    pub fn schedule_auto_health_check(
        &self,
        server_code: &str,
        user_code: Option<&str>,
        locale: &str,
    ) {
        let server_code = server_code.trim();
        if server_code.is_empty() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            tracing::warn!(
                server_code,
                "MCP auto health check skipped: no async runtime"
            );
            return;
        };
        let service = self.clone();
        let server_code = server_code.to_owned();
        let user_code = user_code.map(str::to_owned);
        let locale = locale.to_owned();
        runtime.spawn(async move {
            service
                .auto_verify_server(&server_code, user_code.as_deref(), None, &locale)
                .await;
        });
    }

    /// OAuth-callback hook: after an account of `account_kind` is authorized,
    /// automatically re-check the enabled MCP servers bound to it.
    ///
    /// `provider_id` narrows MCP OAuth servers to `mcp:<server_code>`; for
    /// provider-declared accounts the match is by `account_kind` because MCP
    /// servers only record the account kind.
    pub async fn auto_verify_ready_servers_for_account_kind(
        &self,
        account_kind: &str,
        provider_id: Option<&str>,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
        locale: &str,
    ) {
        let account_kind = account_kind.trim();
        if account_kind.is_empty() {
            return;
        }
        let servers = match self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()
        {
            Ok(servers) => servers,
            Err(error) => {
                tracing::warn!(%error, "MCP auto verify could not list servers");
                return;
            }
        };
        let provider_id = provider_id.map(str::trim).filter(|id| !id.is_empty());
        let matched: Vec<PlatformMcpServerRecord> = servers
            .into_iter()
            .filter(|server| {
                server.enabled && self.capability_available(&server.server_code)
            })
            .filter(|server| {
                if account_kind == MCP_OAUTH_ACCOUNT_KIND {
                    match provider_id {
                        Some(id) => mcp_oauth_provider_id(&server.server_code) == id,
                        None => server.auth_kind == McpServerAuthKind::McpOAuth,
                    }
                } else {
                    server.auth_kind == McpServerAuthKind::ExternalAccount
                        && payload_account_kind(server).as_deref() == Some(account_kind)
                }
            })
            .collect();
        if matched.is_empty() {
            return;
        }
        self.evaluate_and_probe_servers(matched, user_code, workspace_code, locale, true)
            .await;
    }

    /// Capability-pack enable hook: automatically evaluate and (when ready)
    /// background-probe every enabled MCP server owned by `pack_id`.
    ///
    /// `user_code = None` / `workspace_code = None` are supported: the profile
    /// owner bound from `app.rs` and the platform account scope are used. Safe
    /// to call from a spawned task; every error is logged and swallowed.
    pub async fn evaluate_and_probe_pack_servers(
        &self,
        pack_id: &str,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
        locale: &str,
    ) {
        let pack_id = pack_id.trim();
        if pack_id.is_empty() {
            return;
        }
        let servers = match self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()
        {
            Ok(servers) => servers,
            Err(error) => {
                tracing::warn!(%error, pack_id, "MCP pack auto verify could not list servers");
                return;
            }
        };
        let matched: Vec<PlatformMcpServerRecord> = servers
            .into_iter()
            .filter(|server| {
                server.enabled && self.capability_available(&server.server_code)
            })
            .filter(|server| {
                self.capability_resource(&server.server_code)
                    .is_some_and(|resource| resource.pack_id == pack_id)
            })
            .collect();
        if matched.is_empty() {
            return;
        }
        self.evaluate_and_probe_servers(matched, user_code, workspace_code, locale, true)
            .await;
    }
}

impl McpService {
    /// Runs one bounded raw probe against a Google-hosted MCP endpoint after a
    /// failure and returns a localized, actionable diagnosis. The response
    /// body and credentials are never logged or returned.
    async fn google_mcp_diagnostic(
        &self,
        server: &PlatformMcpServerRecord,
        runtime: &McpRuntimeEventIdentity,
    ) -> Option<String> {
        if server.transport_kind != McpServerTransportKind::StreamableHttp
            || !super::diagnostics::is_google_mcp_url(&server.url)
        {
            return None;
        }
        let variables = if runtime.workspace_code.trim().is_empty() {
            self.variables.platform_runtime_variables()
        } else {
            self.variables
                .runtime_variables(runtime.workspace_code.trim())
        }
        .unwrap_or_default()
        .into_iter()
        .map(|variable| (variable.key, variable.value))
        .collect::<HashMap<_, _>>();
        let mut headers = reqwest::header::HeaderMap::new();
        if let Ok(resolved) =
            crate::application::mcp::service::validation::resolve_http_headers(
                server,
                Some(&variables),
            )
        {
            for (name, value) in resolved {
                if let (Ok(name), Ok(value)) = (
                    name.parse::<reqwest::header::HeaderName>(),
                    value.parse::<reqwest::header::HeaderValue>(),
                ) {
                    headers.insert(name, value);
                }
            }
        }
        if matches!(
            server.auth_kind,
            McpServerAuthKind::ExternalAccount | McpServerAuthKind::McpOAuth
        ) && let Ok(Some(provider)) = self.runtime_auth_provider(server, runtime).await
            && let Some(token) = provider.bearer_token().await
            && let Ok(value) = format!("Bearer {token}").parse()
        {
            headers.insert(reqwest::header::AUTHORIZATION, value);
        }
        super::diagnostics::probe_google_mcp_failure(&self.http_client, &server.url, headers)
            .await
            .map(|diagnostic| diagnostic.message(&runtime.locale))
    }
}

fn required_variable_keys(server: &PlatformMcpServerRecord) -> Vec<String> {
    let mut keys = Vec::new();
    if let McpServerAuthKind::BearerStatic = server.auth_kind
        && let Some(token_ref) = server
            .auth_payload
            .as_ref()
            .and_then(|payload| payload.get("tokenRef"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
    {
        keys.push(token_ref.to_string());
    }
    keys.extend(server.headers_variable_refs.values().cloned());
    keys.extend(server.env_variable_refs.values().cloned());
    keys.sort_unstable();
    keys.dedup();
    keys
}

impl McpService {
    // Update the current row rather than writing back a run's stale configuration.
    fn record_runtime_health(&self, server_code: &str, failure: Option<String>) {
        let result = (|| -> Result<(), McpError> {
            let mut repository = self
                .repository
                .lock()
                .expect("MCP repository mutex poisoned");
            let Some(mut server) = repository.get_platform_server(server_code)? else {
                return Ok(());
            };
            server.last_health_status = if failure.is_some() {
                McpHealthStatus::Unhealthy
            } else {
                McpHealthStatus::Healthy
            };
            server.last_health_message = failure.map(|message| {
                crate::application::short_term_memory::redact_sensitive_text(&message)
            });
            server.last_health_checked_at = Some(crate::shared::time::current_timestamp());
            repository.upsert_platform_server(&server)
        })();
        if let Err(error) = result {
            tracing::warn!(server_code, error = ?error, "MCP runtime health update failed");
        }
    }

    fn record_runtime_discovery(
        &self,
        server_code: &str,
        protocol_version: Option<String>,
        skills_preview: Option<Value>,
    ) {
        if protocol_version.is_none() && skills_preview.is_none() {
            return;
        }
        let result = (|| -> Result<(), McpError> {
            let mut repository = self
                .repository
                .lock()
                .expect("MCP repository mutex poisoned");
            let Some(mut server) = repository.get_platform_server(server_code)? else {
                return Ok(());
            };
            if server.mcp_protocol_version != protocol_version {
                server.mcp_protocol_version = protocol_version;
            }
            if skills_preview.is_some() {
                server.discovered_skills_preview = skills_preview;
            }
            repository.upsert_platform_server(&server)
        })();
        if let Err(error) = result {
            tracing::warn!(server_code, error = ?error, "MCP runtime discovery update failed");
        }
    }

    fn resolve_runtime_servers(
        &self,
        workspace_code: &str,
        access_mode: McpAccessMode,
        selected_server_codes: &[String],
        agent_code: Option<&str>,
    ) -> Result<Vec<PlatformMcpServerRecord>, McpError> {
        if !workspace_code.is_empty() {
            self.ensure_active_workspace(workspace_code)?;
        }
        if matches!(access_mode, McpAccessMode::Disabled) {
            return Ok(Vec::new());
        }

        let servers = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()?;
        let policies = if workspace_code.is_empty() {
            Vec::new()
        } else {
            self.repository
                .lock()
                .expect("MCP repository mutex poisoned")
                .list_workspace_server_policies(Some(workspace_code.trim()))?
        };
        let policies_by_server: HashMap<_, _> = policies
            .into_iter()
            .map(|policy| (policy.server_code.clone(), policy))
            .collect();

        let effective_enabled = servers
            .into_iter()
            .filter(|server| {
                let workspace_override_disabled = policies_by_server
                    .get(&server.server_code)
                    .map(|policy| !policy.enabled)
                    .unwrap_or(false);
                server.enabled
                    && !workspace_override_disabled
                    && self.capability_available(&server.server_code)
            })
            .collect::<Vec<_>>();

        match access_mode {
            McpAccessMode::Disabled => Ok(Vec::new()),
            McpAccessMode::AllEnabledServers => Ok(effective_enabled
                .into_iter()
                .filter(|server| {
                    // Isolated capability packs never leak their MCP servers
                    // (nor their dynamically discovered Skills) into another
                    // agent's broad `AllEnabledServers` selection. Dedicated
                    // agents of the pack and explicit `SelectedServers` picks
                    // are unaffected.
                    let Some(agent_code) = agent_code else {
                        return true;
                    };
                    self.capability_resource(&server.server_code)
                        .is_none_or(|owner| {
                            !crate::application::agent::pack_isolated_from_agent(
                                &owner.pack_id,
                                agent_code,
                            )
                        })
                })
                .collect()),
            McpAccessMode::SelectedServers => {
                let selected = normalize_string_codes(selected_server_codes.to_vec());
                let effective_by_code = effective_enabled
                    .into_iter()
                    .map(|server| (server.server_code.clone(), server))
                    .collect::<HashMap<_, _>>();
                Ok(selected
                    .into_iter()
                    .filter_map(|server_code| effective_by_code.get(&server_code).cloned())
                    .collect())
            }
        }
    }
}

/// Direct MCP access for capability surface endpoints (`/packs/{id}/tools`,
/// `/tools/{name}/invoke`). These calls are not part of an Agent run, so the
/// helper materializes the pack's declared and owned MCP servers through the
/// same readiness/auth/connection pipeline as a run, then closes the leases.
impl McpService {
    fn surface_owned_mcp_servers(&self, pack_id: &str, server_codes: &[String]) -> Vec<String> {
        let mut codes: Vec<String> = server_codes
            .iter()
            .map(|code| code.trim().to_owned())
            .filter(|code| !code.is_empty())
            .filter(|code| {
                self.capability_resource(code)
                    .is_some_and(|owner| owner.pack_id == pack_id && owner.available)
            })
            .collect();
        codes.sort();
        codes.dedup();
        codes
    }

    fn surface_mcp_identity(
        &self,
        workspace_code: Option<&str>,
        locale: &str,
        user_code: Option<&str>,
    ) -> McpRuntimeEventIdentity {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_RUN: AtomicU64 = AtomicU64::new(1);
        McpRuntimeEventIdentity {
            run_code: format!(
                "capability-surface-{}-{}",
                crate::shared::time::current_timestamp(),
                NEXT_RUN.fetch_add(1, Ordering::Relaxed)
            ),
            conversation_code: None,
            workspace_code: workspace_code.unwrap_or("").trim().to_owned(),
            user_code: user_code.map(str::to_owned),
            interactive: false,
            event_bus: None,
            health_check: false,
            locale: locale.to_owned(),
        }
    }

    /// Materialize one MCP lease for the given pack-owned server declarations.
    /// Unready/unauthenticated servers are skipped exactly like an Agent run.
    /// The returned session owns the lease; discovery, authorization, schema
    /// validation and the actual tool call all share it (no second handshake,
    /// no TOCTOU window between the validated and the executed tool).
    pub(crate) async fn surface_mcp_session(
        &self,
        pack_id: &str,
        server_codes: &[String],
        workspace_code: Option<&str>,
        locale: &str,
        user_code: Option<&str>,
    ) -> Result<SurfaceMcpSession, String> {
        let servers = self.surface_owned_mcp_servers(pack_id, server_codes);
        if servers.is_empty() {
            return Ok(SurfaceMcpSession::from_leases(Vec::new()));
        }
        let identity = self.surface_mcp_identity(workspace_code, locale, user_code);
        let variables = self.readiness_variable_values(workspace_code);
        let registry = ToolRegistry::default();
        Box::pin(self.materialize_runtime_tools(
            &identity,
            McpAccessMode::SelectedServers,
            &servers,
            &variables,
            &registry,
            "",
        ))
        .await
        .map_err(|error| error.to_string())?;
        let leases = registry.take_framework_leases(&identity.run_code);
        Ok(SurfaceMcpSession::from_leases(leases))
    }

    /// Enumerate the MCP tools of the given pack-owned server declarations.
    /// Unready/unauthenticated servers are skipped exactly like an Agent run.
    pub(crate) async fn surface_mcp_tools(
        &self,
        pack_id: &str,
        server_codes: &[String],
        workspace_code: Option<&str>,
        locale: &str,
        user_code: Option<&str>,
    ) -> Result<Vec<SurfaceMcpTool>, String> {
        let session = self
            .surface_mcp_session(pack_id, server_codes, workspace_code, locale, user_code)
            .await?;
        let tools = session.tools().to_vec();
        session.close().await;
        Ok(tools)
    }
}

fn normalize_string_codes(values: Vec<String>) -> Vec<String> {
    let mut normalized = values
        .into_iter()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    normalized.sort_unstable();
    normalized.dedup();
    normalized
}

fn runtime_warning(server: &PlatformMcpServerRecord, detail: &str) -> RuntimeMcpWarning {
    RuntimeMcpWarning {
        server_code: server.server_code.clone(),
        server_name: server.name.clone(),
        message: format!(
            "MCP server `{}` is unavailable; continuing without its tools. {detail}",
            server.name
        ),
    }
}

/// Gentle, localized warning for an interactive run that skipped a server only
/// because its account/scopes are not ready yet (not a connection failure).
fn runtime_readiness_warning(
    server: &PlatformMcpServerRecord,
    detail: &str,
    locale: &str,
) -> RuntimeMcpWarning {
    let message = tron_i18n::t!(
        "tron.mcp.readiness.runtime_warning",
        locale = locale,
        server = server.name.as_str(),
        detail = detail
    );
    RuntimeMcpWarning {
        server_code: server.server_code.clone(),
        server_name: server.name.clone(),
        message,
    }
}

fn runtime_error_message(error: &McpError) -> String {
    match error {
        McpError::RuntimeDiscoveryFailed(message) | McpError::VerificationFailed(message) => {
            message.clone()
        }
        other => other.to_string(),
    }
}

/// Presents in-flight MCP elicitation prompts through the chat SSE channel and
/// waits for the `POST /chats/{session}/elicitations/{id}/respond` answer.
struct HubMcpElicitationHandler {
    hub: Arc<McpElicitationHub>,
    event_bus: crate::shared::event_bus::EventBusHandle,
    runtime: McpRuntimeEventIdentity,
    server_code: String,
    server_name: String,
    provider_id: String,
    account_kind: String,
    ttl_seconds: u64,
}

#[async_trait::async_trait]
impl McpElicitationHandler for HubMcpElicitationHandler {
    async fn elicit(
        &self,
        request: McpElicitationRequest,
        cancellation: CancellationToken,
    ) -> Result<ElicitResult, McpElicitationError> {
        let mode = match request.mode {
            PluginElicitationMode::Form => McpElicitationRequestMode::Form,
            PluginElicitationMode::Url => McpElicitationRequestMode::Url,
        };
        let event_publisher = McpElicitationEventPublisher::new(
            self.event_bus.clone(),
            self.runtime.workspace_code.clone(),
            self.runtime.user_code.clone(),
        );
        let (view, receiver) = self.hub.register(McpPendingElicitation {
            run_code: self.runtime.run_code.clone(),
            session_code: self.runtime.conversation_code.clone(),
            server_code: self.server_code.clone(),
            server_name: Some(self.server_name.clone()),
            provider_id: self.provider_id.clone(),
            account_kind: self.account_kind.clone(),
            tool_name: None,
            message: request.message.clone(),
            mode,
            requested_schema: request.requested_schema.clone(),
            url: request.url.clone(),
            origin: request.origin.clone(),
            ttl_seconds: self.ttl_seconds,
            event_publisher: Some(event_publisher),
        });
        let elicitation_id = view.elicitation_id.clone();
        struct ElicitationCleanupGuard {
            hub: Arc<McpElicitationHub>,
            elicitation_id: String,
        }
        impl Drop for ElicitationCleanupGuard {
            fn drop(&mut self) {
                self.hub.cancel_one(&self.elicitation_id, "handler_dropped");
            }
        }
        let _cleanup_guard = ElicitationCleanupGuard {
            hub: Arc::clone(&self.hub),
            elicitation_id: elicitation_id.clone(),
        };
        let value = serde_json::to_value(&view).unwrap_or_else(|_| json!({}));
        publish_mcp_runtime_event(
            &self.event_bus,
            &McpRuntimeEventContext {
                run_code: &self.runtime.run_code,
                conversation_code: self.runtime.conversation_code.as_deref(),
                workspace_code: &self.runtime.workspace_code,
                user_code: self.runtime.user_code.as_deref(),
            },
            "agent.mcp.elicitation_requested",
            "MCP elicitation requested",
            value,
        );
        let ttl = Duration::from_secs(self.ttl_seconds.max(1));
        let conversion = |decision: McpElicitationDecision| match decision {
            McpElicitationDecision::Accept(content) if !content.is_null() => {
                ElicitResult::new(ElicitationAction::Accept).with_content(content)
            }
            McpElicitationDecision::Accept(_) => {
                ElicitResult::new(ElicitationAction::Accept)
            }
            McpElicitationDecision::Decline => ElicitResult::new(ElicitationAction::Decline),
            McpElicitationDecision::Cancel => ElicitResult::new(ElicitationAction::Cancel),
        };
        tokio::select! {
            biased;
            decision = receiver => match decision {
                Ok(decision) => Ok(conversion(decision)),
                Err(_) => Err(McpElicitationError::Cancelled),
            },
            _ = cancellation.cancelled() => {
                self.hub.cancel_one(&elicitation_id, "client_cancelled");
                Err(McpElicitationError::Cancelled)
            }
            _ = tokio::time::sleep(ttl) => {
                self.hub.expire(&elicitation_id);
                Ok(ElicitResult::new(ElicitationAction::Cancel))
            }
        }
    }
}

struct CurrentMcpTool {
    inner: std::sync::Arc<dyn fw::Tool>,
    service: McpService,
    server: String,
    tool: String,
    runtime: McpRuntimeEventIdentity,
}

impl CurrentMcpTool {
    async fn publish_step_up(&self, server: &PlatformMcpServerRecord, failure: &McpToolFailure) {
        let (provider_id, account_kind) = self.service.server_auth_identity(server).await;
        let mut missing_scopes = failure.required_scopes.clone();
        if missing_scopes.is_empty() {
            missing_scopes = self
                .service
                .missing_scopes_for_server(server, self.runtime.user_code.as_deref())
                .await;
        }
        // A Google-hosted server may reject the client or report a disabled
        // Cloud API instead of a plain scope challenge; surface that exact
        // console hint alongside the step-up card when present.
        let diagnostic = self
            .service
            .google_mcp_diagnostic(server, &self.runtime)
            .await;
        let value = json!({
            "providerId": provider_id,
            "accountKind": account_kind,
            "serverCode": server.server_code,
            "serverName": server.name,
            "missingScopes": missing_scopes,
            "runCode": self.runtime.run_code,
            "sessionCode": self.runtime.conversation_code,
            "resourceMetadata": failure.resource_metadata,
            "error": failure.error,
            "errorDescription": failure.error_description,
            "reason": failure.code,
            "diagnostic": diagnostic,
        });
        let Some(event_bus) = self.runtime.event_bus.as_ref() else {
            return;
        };
        publish_mcp_runtime_event(
            event_bus,
            &McpRuntimeEventContext {
                run_code: &self.runtime.run_code,
                conversation_code: self.runtime.conversation_code.as_deref(),
                workspace_code: &self.runtime.workspace_code,
                user_code: self.runtime.user_code.as_deref(),
            },
            "agent.mcp.step_up_auth_required",
            "MCP step-up authorization required",
            value,
        );
    }
}

impl McpService {
    /// Scopes a server's declared/auth binding expects but the connected
    /// account has not granted. Used to make a 401 challenge actionable even
    /// when the server did not include a `scope` parameter.
    async fn missing_scopes_for_server(
        &self,
        server: &PlatformMcpServerRecord,
        user_code: Option<&str>,
    ) -> Vec<String> {
        let Some(user_code) = user_code.map(str::trim).filter(|code| !code.is_empty()) else {
            return Vec::new();
        };
        let Ok(service) = self.external_accounts() else {
            return Vec::new();
        };
        let Ok(accounts) = service
            .list_accounts(
                user_code,
                crate::domain::external_account::PLATFORM_WORKSPACE_CODE,
            )
            .await
        else {
            return Vec::new();
        };
        let account = match server.auth_kind {
            McpServerAuthKind::ExternalAccount => {
                let kind = payload_account_kind(server).unwrap_or_default();
                accounts
                    .iter()
                    .find(|view| view.account_kind == kind && view.is_default)
                    .or_else(|| accounts.iter().find(|view| view.account_kind == kind))
                    .cloned()
            }
            McpServerAuthKind::McpOAuth => {
                let provider_id = mcp_oauth_provider_id(&server.server_code);
                accounts
                    .iter()
                    .find(|view| {
                        view.provider_id == provider_id
                            && view.status
                                == crate::domain::external_account::ExternalAccountStatus::Connected
                    })
                    .cloned()
            }
            _ => None,
        };
        let requested = payload_scopes(server);
        match account {
            Some(account) => requested
                .into_iter()
                .filter(|scope| !account.granted_scopes.contains(scope))
                .collect(),
            None => requested,
        }
    }

    /// Host-side bridge for durable MRTR `InteractionRequest` pauses.
    ///
    /// `McpMrtrMode::Interaction` maps a 2026-07-28 `input_required` result to
    /// an `InteractionRequest` whose `presentation.kind` is
    /// `mcp_elicitation`. The Framework react loop currently does not replay
    /// the original `tools/call` after an Input interaction answer (see
    /// `eliteforge-agent-official-plugin-react/src/engine.rs::apply_resume`
    /// → `InteractionKind::Input`), so Tron performs the continuation itself:
    /// reconnect to the same server with the resolved credentials, send
    /// `inputResponses` + `requestState` through `McpClient::resume_tool_call`
    /// and return the final `ToolOutput` for
    /// `host_interactions::apply_answers` to attach to the answer message.
    /// Returns `None` when the prompt is not an MCP MRTR interaction, the
    /// continuation fails, or the server asks for another input round.
    pub(crate) async fn resume_mrtr_interaction(
        &self,
        context: &crate::domain::agent::AgentRunContext,
        presentation: &Value,
        arguments: Value,
        answer: &Value,
    ) -> Option<Value> {
        let presentation: McpElicitationPresentation =
            serde_json::from_value(presentation.clone()).ok()?;
        if presentation.kind != MCP_ELICITATION_PRESENTATION_KIND
            || presentation.protocol != "mrtr"
        {
            return None;
        }
        let server = self.server_by_runtime_namespace(&presentation.namespace)?;
        let inputs = input_responses_from_value(answer.clone()).ok()?;
        let runtime = McpRuntimeEventIdentity {
            run_code: context.run_code.clone(),
            conversation_code: context.conversation_code.clone(),
            workspace_code: context.workspace_code.clone(),
            user_code: context.user_code.clone(),
            interactive: true,
            event_bus: None,
            health_check: false,
            locale: context.locale.clone(),
        };
        let variables: HashMap<String, String> = if context.workspace_code.trim().is_empty() {
            self.variables.platform_runtime_variables()
        } else {
            self.variables
                .runtime_variables(context.workspace_code.trim())
        }
        .unwrap_or_default()
        .into_iter()
        .map(|variable| (variable.key, variable.value))
        .collect();
        let config = self
            .connection_config(&server, &variables, &runtime)
            .await
            .ok()?;
        let client = McpClient::connect(config).await.ok()?;
        let cancellation = CancellationToken::new();
        let outcome = client
            .resume_tool_call(
                &presentation.tool,
                arguments,
                inputs,
                presentation.request_state.clone(),
                &cancellation,
            )
            .await;
        let _ = client.close().await;
        match outcome {
            Ok(output) => match &output.effect {
                // Another input round is needed; the host cannot chain durable
                // prompts from here, so keep the plain answer message.
                fw::ToolEffect::RequestInput(_) => None,
                _ => serde_json::to_value(&output).ok(),
            },
            Err(error) => {
                tracing::warn!(
                    server_code = %server.server_code,
                    tool = %presentation.tool,
                    error = %error,
                    "MRTR continuation after a durable interaction answer failed"
                );
                None
            }
        }
    }

    fn server_by_runtime_namespace(&self, namespace: &str) -> Option<PlatformMcpServerRecord> {
        let servers = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()
            .ok()?;
        servers
            .into_iter()
            .find(|server| runtime_namespace(&server.server_code) == namespace)
    }
}

use eliteforge_agent_official_plugin_tools_mcp::McpToolFailure;

#[async_trait::async_trait]
impl fw::Tool for CurrentMcpTool {
    async fn call(
        &self,
        args: Value,
        run: &fw::RunContext,
    ) -> Result<fw::ToolOutput, fw::ToolError> {
        let server = self
            .service
            .get_platform_server(&self.server)
            .map_err(|error| {
                fw::ToolError::Failed(format!(
                    "MCP server `{}` lookup failed: {error}",
                    self.server
                ))
            })?;
        if !self.service.capability_available(&self.server) || !server.enabled {
            return Err(fw::ToolError::Failed(format!(
                "MCP server `{}` or its capability package is disabled",
                self.server
            )));
        }
        match self.inner.call(args, run).await {
            Ok(output) => {
                if let Some(failure) = mcp_tool_failure(&output) {
                    // A 401/403 challenge is a typed, non-indeterminate tool
                    // result: surface one-click step-up auth instead of
                    // replaying the call.
                    self.publish_step_up(&server, &failure).await;
                }
                Ok(output)
            }
            Err(error) => {
                let (indeterminate, detail) = match error {
                    fw::ToolError::Indeterminate(detail) => (true, detail),
                    fw::ToolError::Failed(detail) => (false, detail),
                };
                let detail = match self
                    .service
                    .google_mcp_diagnostic(&server, &self.runtime)
                    .await
                {
                    Some(diagnostic) => format!("{detail}\n{diagnostic}"),
                    None => detail,
                };
                let message = format!(
                    "MCP server `{}`, tool `{}`: {detail}",
                    self.server, self.tool
                );
                if indeterminate {
                    self.service
                        .record_runtime_health(&self.server, Some(message.clone()));
                    // A failed response does not prove that the remote operation
                    // had no effect. Preserve uncertainty and never replay it.
                    Err(fw::ToolError::Indeterminate(message))
                } else {
                    Err(fw::ToolError::Failed(message))
                }
            }
        }
    }
}
