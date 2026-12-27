//! Accurate diagnostics for Google-hosted remote MCP failures.
//!
//! The MCP client sanitises transport errors, so the actionable Google
//! console hints are not visible in the framework's error text. When a
//! Google-hosted server fails we perform one short raw probe with the same
//! credentials (never logged) and classify the response. The probe prefers the
//! modern `server/discover` + `tools/list` lifecycle and falls back to the
//! legacy `initialize` handshake:
//!
//! * `SERVICE_DISABLED` / `accessNotConfigured`: the Cloud project has not
//!   enabled the product API or the matching `*mcp.googleapis.com` API.
//! * `invalid_client` / an OAuth client that is not enabled for an
//!   "AI-powered agent": the OAuth client must opt into agent use.
//!
//! The probe body is bounded and never echoed back; only the localized
//! diagnostic text is returned.

use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, WWW_AUTHENTICATE};
use serde_json::{Value, json};

const MODERN_PROTOCOL_VERSION: &str = "2026-07-28";

/// A classifiable Google MCP setup problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpDiagnostic {
    GoogleServiceDisabled,
    GoogleOAuthClientNotEnabledForAgent,
    /// Locally the account looked granted, but the remote API still rejected
    /// the token for missing OAuth scopes (for example a partial consent or a
    /// scope revoked at the provider).
    GoogleInsufficientScopes,
}

impl McpDiagnostic {
    pub(crate) fn message(self, locale: &str) -> String {
        match self {
            Self::GoogleServiceDisabled => tron_i18n::t!(
                "tron.mcp.diagnostic.google_service_disabled",
                locale = locale
            )
            .into_owned(),
            Self::GoogleOAuthClientNotEnabledForAgent => tron_i18n::t!(
                "tron.mcp.diagnostic.google_oauth_client_not_ai_agent",
                locale = locale
            )
            .into_owned(),
            Self::GoogleInsufficientScopes => tron_i18n::t!(
                "tron.mcp.diagnostic.google_insufficient_scopes",
                locale = locale
            )
            .into_owned(),
        }
    }
}

/// True when the URL points at a Google-hosted API endpoint
/// (`gmailmcp.googleapis.com`, `calendarmcp.googleapis.com`, ...).
pub(crate) fn is_google_mcp_url(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .is_some_and(|host| {
            let host = host.to_ascii_lowercase();
            host == "googleapis.com" || host.ends_with(".googleapis.com")
        })
}

/// Classifies a Google error response. Pure and deterministic so the same
/// logic applies to health checks, runtime discovery and tool-call failures.
pub(crate) fn classify_google_mcp_failure(status: u16, body: &str) -> Option<McpDiagnostic> {
    let lower = body.to_ascii_lowercase();
    let service_disabled = lower.contains("service_disabled")
        || lower.contains("servicedisabled")
        || lower.contains("service disabled")
        || lower.contains("accessnotconfigured")
        || lower.contains("has not been used in project")
        || lower.contains("api has not been used")
        || (status == 403 && lower.contains("disabled"));
    if service_disabled {
        return Some(McpDiagnostic::GoogleServiceDisabled);
    }
    let client_rejected = lower.contains("ai-powered agent")
        || lower.contains("ai powered agent")
        || lower.contains("invalid_client")
        || lower.contains("unauthorized_client")
        || lower.contains("invalid client")
        || lower.contains("oauth client was not found")
        || lower.contains("client was not found")
        || lower.contains("client_id is invalid")
        || (status == 401
            && (lower.contains("oauth client")
                || lower.contains("client_id")
                || lower.contains("client id")));
    if client_rejected {
        return Some(McpDiagnostic::GoogleOAuthClientNotEnabledForAgent);
    }
    // Remote fallback for an account that appears locally granted (or was
    // granted through an older consent) but whose token is rejected for missing
    // scopes. Google surfaces this as 403 `ACCESS_TOKEN_SCOPE_INSUFFICIENT`,
    // `insufficientPermissions` or a bare RFC 6750 `insufficient_scope`.
    let insufficient_scopes = lower.contains("insufficient_scope")
        || lower.contains("insufficient scope")
        || lower.contains("insufficient_scopes")
        || lower.contains("insufficient authentication scopes")
        || lower.contains("access_token_scope_insufficient")
        || lower.contains("insufficientpermissions")
        || lower.contains("insufficient permissions")
        || lower.contains("scope was not granted")
        || lower.contains("scopes not granted");
    if insufficient_scopes {
        return Some(McpDiagnostic::GoogleInsufficientScopes);
    }
    None
}

fn modern_meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": MODERN_PROTOCOL_VERSION,
        "io.modelcontextprotocol/clientInfo": {
            "name": "tron",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

fn probe_response_text(challenge: &str, body: &str) -> String {
    if challenge.is_empty() {
        body.to_owned()
    } else {
        format!("{challenge}\n{body}")
    }
}

async fn read_probe_response(response: reqwest::Response) -> Option<(u16, String, String)> {
    let status = response.status().as_u16();
    // Some OAuth/MCP endpoints send an empty body and only a
    // `WWW-Authenticate: Bearer error="insufficient_scope"` challenge; include
    // the bounded challenge so the remote fallback can still classify it.
    let challenge = response
        .headers()
        .get(WWW_AUTHENTICATE)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.chars().take(2048).collect::<String>())
        .unwrap_or_default();
    let bytes = response.bytes().await.ok()?;
    let bounded = &bytes[..bytes.len().min(256 * 1024)];
    Some((
        status,
        challenge,
        String::from_utf8_lossy(bounded).into_owned(),
    ))
}

/// Probe the modern lifecycle first. `server/discover` succeeds even without a
/// valid token, so a following `tools/list` is what exercises the credential
/// and surfaces Google's status code. Returns `None` when the server does not
/// speak the modern lifecycle or the probe cannot classify the answer.
async fn probe_google_modern_failure(
    http: &reqwest::Client,
    url: &str,
    headers: &HeaderMap,
) -> Option<McpDiagnostic> {
    let discover = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "server/discover",
        "params": { "_meta": modern_meta() },
    });
    let response = http
        .post(url)
        .headers(headers.clone())
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", MODERN_PROTOCOL_VERSION)
        .header("mcp-method", "server/discover")
        .timeout(Duration::from_secs(10))
        .json(&discover)
        .send()
        .await
        .ok()?;
    let (status, _, body) = read_probe_response(response).await?;
    if !(200..300).contains(&status) {
        return None;
    }
    let supported = serde_json::from_str::<Value>(&body)
        .ok()?
        .get("result")?
        .get("supportedVersions")?
        .as_array()?
        .iter()
        .any(|version| version.as_str() == Some(MODERN_PROTOCOL_VERSION));
    if !supported {
        return None;
    }

    let list_tools = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": { "_meta": modern_meta() },
    });
    let response = http
        .post(url)
        .headers(headers.clone())
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .header("mcp-protocol-version", MODERN_PROTOCOL_VERSION)
        .header("mcp-method", "tools/list")
        .timeout(Duration::from_secs(10))
        .json(&list_tools)
        .send()
        .await
        .ok()?;
    let (status, challenge, body) = read_probe_response(response).await?;
    if let Some(diagnostic) =
        classify_google_mcp_failure(status, &probe_response_text(&challenge, &body))
    {
        return Some(diagnostic);
    }
    // A 403 without an auth challenge is how Google's MCP gateway reports a
    // disabled product API or MCP API (it may still include a harmless result
    // body). Scope problems carry `WWW-Authenticate: insufficient_scope` and
    // are classified above.
    if status == 403 && challenge.is_empty() {
        return Some(McpDiagnostic::GoogleServiceDisabled);
    }
    None
}

/// Legacy `initialize` probe used when the endpoint does not expose the
/// modern lifecycle. Returns `None` when the endpoint answers normally or the
/// probe itself fails.
async fn probe_google_legacy_failure(
    http: &reqwest::Client,
    url: &str,
    headers: HeaderMap,
) -> Option<McpDiagnostic> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {
                "name": "tron",
                "version": env!("CARGO_PKG_VERSION"),
            },
        },
    });
    let response = http
        .post(url)
        .headers(headers)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .timeout(Duration::from_secs(10))
        .json(&body)
        .send()
        .await
        .ok()?;
    let (status, challenge, body) = read_probe_response(response).await?;
    classify_google_mcp_failure(status, &probe_response_text(&challenge, &body))
}

/// Sends one bounded Google MCP probe to observe the server error. Modern
/// protocol failures are checked first, then the legacy handshake is used for
/// servers that do not implement `server/discover`.
pub(crate) async fn probe_google_mcp_failure(
    http: &reqwest::Client,
    url: &str,
    headers: HeaderMap,
) -> Option<McpDiagnostic> {
    if let Some(diagnostic) = probe_google_modern_failure(http, url, &headers).await {
        return Some(diagnostic);
    }
    probe_google_legacy_failure(http, url, headers).await
}
