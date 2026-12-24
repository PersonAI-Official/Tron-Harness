//! Dynamic bearer-token sources for remote MCP Streamable HTTP connections.
//!
//! Tokens are minted per request from the external-account vault (single-flight
//! refresh, encrypted at rest) and never frozen into the MCP connection.

use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use eliteforge_agent_external_account::ExternalCredentialRequest;
use eliteforge_agent_official_plugin_tools_mcp::McpHttpAuthProvider;

use crate::application::external_account::ExternalAccountService;

/// Refresh a cached access token this many milliseconds before it expires.
const EXPIRY_LEEWAY_MILLIS: i64 = 30_000;

#[derive(Clone)]
struct CachedBearer {
    token: String,
    expires_at_millis: i64,
}

/// Leases short-lived access tokens for one MCP server from an external
/// account (declared `ExternalAccount` binding) or an MCP OAuth connection.
#[derive(Clone)]
pub(crate) struct BrokerMcpAuthProvider {
    service: Arc<ExternalAccountService>,
    user_code: Option<String>,
    workspace_code: String,
    account_kind: String,
    account_code: Option<String>,
    scopes: Vec<String>,
    /// RFC 8707 resource indicator. Only MCP OAuth connections set it; pack
    /// providers (for example Google) must not receive an unknown `resource`
    /// form parameter during refresh.
    resource: Option<String>,
    cached: Arc<Mutex<Option<CachedBearer>>>,
}

impl BrokerMcpAuthProvider {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        service: Arc<ExternalAccountService>,
        user_code: Option<String>,
        workspace_code: impl Into<String>,
        account_kind: impl Into<String>,
        account_code: Option<String>,
        scopes: Vec<String>,
        resource: Option<String>,
    ) -> Self {
        Self {
            service,
            user_code,
            workspace_code: workspace_code.into(),
            account_kind: account_kind.into(),
            account_code,
            scopes,
            resource,
            cached: Arc::new(Mutex::new(None)),
        }
    }

    fn now_millis() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(u128::from(i64::MAX as u64)) as i64
    }

    fn cached_token(&self) -> Option<String> {
        let cached = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        cached
            .as_ref()
            .filter(|token| token.expires_at_millis - EXPIRY_LEEWAY_MILLIS > Self::now_millis())
            .map(|token| token.token.clone())
    }

    async fn acquire(&self, force_refresh: bool) -> Option<String> {
        if !force_refresh && let Some(token) = self.cached_token() {
            return Some(token);
        }
        let user_code = self
            .user_code
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())?;
        let workspace_code = if self.workspace_code.trim().is_empty() {
            crate::domain::external_account::PLATFORM_WORKSPACE_CODE
        } else {
            self.workspace_code.as_str()
        };
        let request = ExternalCredentialRequest {
            account_kind: self.account_kind.clone(),
            scopes: self.scopes.clone(),
            account_code: self.account_code.clone(),
            force_refresh,
            resource: self.resource.clone(),
        };
        match self
            .service
            .acquire_credential(user_code, workspace_code, &request)
            .await
        {
            Ok(lease) => {
                let token = lease.bearer_token.expose().to_owned();
                let expires_at_millis = i64::try_from(lease.expires_at).unwrap_or(i64::MAX);
                *self.cached.lock().unwrap_or_else(|e| e.into_inner()) = Some(CachedBearer {
                    token: token.clone(),
                    expires_at_millis,
                });
                Some(token)
            }
            Err(error) => {
                tracing::warn!(
                    account_kind = %self.account_kind,
                    error = %error,
                    "MCP bearer credential acquisition failed"
                );
                None
            }
        }
    }
}

#[async_trait]
impl McpHttpAuthProvider for BrokerMcpAuthProvider {
    async fn bearer_token(&self) -> Option<String> {
        self.acquire(false).await
    }

    async fn force_refresh(&self) -> Option<String> {
        *self.cached.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.acquire(true).await
    }
}
