//! Accurate diagnostics for Google-hosted remote MCP failures.
//!
//! The MCP client sanitises transport errors, so the actionable Google
//! console hints are not visible in the framework's error text. When a
//! Google-hosted server fails we perform one short raw `initialize` probe
//! (with the same credentials, never logged) and classify the response body:
//!
//! * `SERVICE_DISABLED` / `accessNotConfigured`: the Cloud project has not
//!   enabled the product API or the matching `*mcp.googleapis.com` API.
//! * `invalid_client` / an OAuth client that is not enabled for an
//!   "AI-powered agent": the OAuth client must opt into agent use.
//!
//! The probe body is bounded and never echoed back; only the localized
//! diagnostic text is returned.

use std::time::Duration;

use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap};
use serde_json::json;

/// A classifiable Google MCP setup problem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpDiagnostic {
    GoogleServiceDisabled,
    GoogleOAuthClientNotEnabledForAgent,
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
    None
}

/// Sends one bounded MCP `initialize` request to observe the Google error body.
/// Returns `None` when the endpoint answers normally or the probe itself fails.
pub(crate) async fn probe_google_mcp_failure(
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
    let status = response.status().as_u16();
    let bytes = response.bytes().await.ok()?;
    let bounded = &bytes[..bytes.len().min(256 * 1024)];
    let text = String::from_utf8_lossy(bounded);
    classify_google_mcp_failure(status, &text)
}
