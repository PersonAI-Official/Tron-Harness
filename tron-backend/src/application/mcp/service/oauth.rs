//! MCP OAuth 2.1 (RFC 9728 + RFC 8414/OIDC + CIMD/DCR) authorization glue.
//!
//! Discovery results are stored on the server record (`auth_payload.oauth`)
//! and the resulting provider is exposed to `ExternalAccountService` as
//! `provider_id = mcp:<server_code>` / `account_kind = "mcp_oauth"`. Credentials
//! live in the encrypted external-account vault; the browser callback reuses
//! `/api/v1/external-accounts/oauth/callback`.

use std::collections::BTreeMap;
use std::sync::Arc;

use eliteforge_agent_external_account::{
    ExternalScopeDescriptor, OAuth2McpDiscoveryRequest, OAuth2ProviderSpec, SecretValue,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::McpService;
use crate::{
    application::external_account::{ExternalAccountCatalogProvider, RegisteredProvider},
    domain::{
        external_account::PLATFORM_WORKSPACE_CODE,
        mcp::{McpError, McpServerAuthKind, PlatformMcpServerRecord},
    },
    shared::time::current_timestamp,
};

/// Account kind shared by every MCP OAuth 2.1 connection; the provider id
/// (`mcp:<server_code>`) distinguishes servers.
pub const MCP_OAUTH_ACCOUNT_KIND: &str = "mcp_oauth";
const ENVELOPE_PREFIX: &str = "enc:v1:";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthAuthorizeView {
    pub provider_id: String,
    pub account_kind: String,
    pub session_id: String,
    pub authorize_url: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthStatusView {
    pub provider_id: String,
    pub account_kind: String,
    pub authorized: bool,
    pub account_code: Option<String>,
    pub status: Option<String>,
    pub granted_scopes: Vec<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthDisconnectView {
    pub provider_id: String,
    pub disconnected: bool,
}

/// Non-sensitive summary of a server's persisted MCP OAuth discovery for HTTP
/// response VOs. Deliberately excludes the provider spec, client id/secret
/// envelope and any endpoint credentials.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct McpOAuthDiscoverySummary {
    pub registration_method: String,
    pub discovered_at: Option<String>,
    pub authorization_servers: Vec<String>,
    pub scopes_supported: Vec<String>,
}

/// Server-managed discovery output persisted under `auth_payload.oauth`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredMcpOAuthDiscovery {
    /// Provider spec with `client_secret` removed. The secret is stored as a
    /// separate ciphertext envelope below.
    provider_spec: OAuth2ProviderSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    client_secret_encrypted: Option<String>,
    #[serde(default)]
    registration_method: String,
    #[serde(default)]
    discovered_at: String,
    #[serde(default)]
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

pub fn mcp_oauth_provider_id(server_code: &str) -> String {
    format!("mcp:{server_code}")
}

fn client_secret_aad(server_code: &str) -> String {
    format!("mcp-oauth-client-secret:{server_code}")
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

fn push_unique(target: &mut Vec<String>, value: &str) {
    let value = value.trim();
    if !value.is_empty() && !target.iter().any(|item| item == value) {
        target.push(value.to_owned());
    }
}

impl McpService {
    pub(super) fn external_accounts(
        &self,
    ) -> Result<Arc<crate::application::external_account::ExternalAccountService>, McpError> {
        self.external_accounts
            .get()
            .cloned()
            .ok_or(McpError::OAuthUnavailable)
    }

    /// Inert provider catalog synthesized from persisted MCP OAuth discovery
    /// without decrypting client secrets.
    pub(crate) fn oauth_catalog_providers(&self) -> Vec<ExternalAccountCatalogProvider> {
        let servers = match self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()
        {
            Ok(servers) => servers,
            Err(_) => return Vec::new(),
        };
        servers
            .into_iter()
            .filter(|server| server.auth_kind == McpServerAuthKind::McpOAuth)
            .filter_map(|server| {
                let stored = self.stored_discovery_raw(&server)?;
                let provider_id = stored.provider_spec.id.clone();
                let has_managed_client_secret = stored
                    .client_secret_encrypted
                    .as_deref()
                    .is_some_and(|value| !value.trim().is_empty())
                    || stored
                        .provider_spec
                        .client_secret
                        .as_ref()
                        .is_some_and(|secret| !secret.is_empty());
                Some(ExternalAccountCatalogProvider {
                    pack_id: provider_id,
                    pack_name: server.name,
                    spec: stored.provider_spec,
                    resource: Some(server.url),
                    has_managed_client_secret,
                })
            })
            .collect()
    }

    /// Provider registrations synthesized from persisted MCP OAuth discovery.
    /// Called by the Framework host's external-account runtime snapshot.
    pub(crate) fn oauth_registered_providers(&self) -> Vec<RegisteredProvider> {
        let servers = match self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()
        {
            Ok(servers) => servers,
            Err(_) => return Vec::new(),
        };
        servers
            .into_iter()
            .filter(|server| server.auth_kind == McpServerAuthKind::McpOAuth)
            .filter_map(|server| self.registered_provider(&server))
            .collect()
    }

    /// Parses the persisted discovery contract without touching the encrypted
    /// client secret (safe for non-sensitive UI summaries).
    fn stored_discovery_raw(
        &self,
        server: &PlatformMcpServerRecord,
    ) -> Option<StoredMcpOAuthDiscovery> {
        let raw = server
            .auth_payload
            .as_ref()
            .and_then(|payload| payload.get("oauth"))?
            .clone();
        serde_json::from_value(raw).ok()
    }

    fn stored_discovery(
        &self,
        server: &PlatformMcpServerRecord,
    ) -> Option<StoredMcpOAuthDiscovery> {
        let mut stored = self.stored_discovery_raw(server)?;
        if let Some(encoded) = stored.client_secret_encrypted.as_deref() {
            let plain = encoded.strip_prefix(ENVELOPE_PREFIX)?;
            let encrypted = serde_json::from_str(plain).ok()?;
            let secret = self
                .cipher
                .decrypt(
                    &encrypted,
                    client_secret_aad(&server.server_code).as_bytes(),
                )
                .ok()?;
            stored.provider_spec.client_secret = Some(SecretValue::new(secret));
        }
        Some(stored)
    }

    /// Non-sensitive discovery summary for HTTP response VOs. Never returns
    /// the provider spec, client secret envelope or other server-managed state.
    pub fn mcp_oauth_discovery_summary(
        &self,
        server: &PlatformMcpServerRecord,
    ) -> Option<McpOAuthDiscoverySummary> {
        if server.auth_kind != McpServerAuthKind::McpOAuth {
            return None;
        }
        let stored = self.stored_discovery_raw(server)?;
        Some(McpOAuthDiscoverySummary {
            registration_method: stored.registration_method,
            discovered_at: (!stored.discovered_at.trim().is_empty())
                .then_some(stored.discovered_at),
            authorization_servers: stored.authorization_servers,
            scopes_supported: stored.scopes_supported,
        })
    }

    fn registered_provider(&self, server: &PlatformMcpServerRecord) -> Option<RegisteredProvider> {
        let stored = self.stored_discovery(server)?;
        let provider_id = stored.provider_spec.id.clone();
        Some(RegisteredProvider {
            pack_id: provider_id.clone(),
            pack_name: server.name.clone(),
            spec: stored.provider_spec,
            resource: Some(server.url.clone()),
        })
    }

    fn encrypt_client_secret(
        &self,
        server_code: &str,
        secret: &SecretValue,
    ) -> Result<String, McpError> {
        let encrypted = self
            .cipher
            .encrypt(secret.expose(), client_secret_aad(server_code).as_bytes())
            .map_err(|_| McpError::OAuthUnavailable)?;
        serde_json::to_string(&encrypted)
            .map(|json| format!("{ENVELOPE_PREFIX}{json}"))
            .map_err(|_| McpError::OAuthUnavailable)
    }

    /// Ensures persisted `auth_payload.oauth` never retains a plaintext
    /// `providerSpec.clientSecret`: move any plaintext value into the encrypted
    /// envelope (if absent) and remove the plaintext field.
    ///
    /// Used by every path that writes discovery data back (authorize, manifest
    /// reconcile, server update). It is idempotent and never fails the caller:
    /// if encryption is unavailable the plaintext is still removed (the caller
    /// would need to re-authorize/discover).
    pub(super) fn scrub_stored_oauth_secret(&self, server_code: &str, oauth: &mut Value) {
        let Some(object) = oauth.as_object_mut() else {
            return;
        };
        let Some(spec) = object
            .get_mut("providerSpec")
            .and_then(Value::as_object_mut)
        else {
            return;
        };
        let Some(secret) = spec.remove("clientSecret") else {
            return;
        };
        let Some(secret) = secret
            .as_str()
            .map(str::to_owned)
            .filter(|value| !value.is_empty())
        else {
            return;
        };
        let has_envelope = object
            .get("clientSecretEncrypted")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
        if has_envelope {
            return;
        }
        match self.encrypt_client_secret(server_code, &SecretValue::new(secret)) {
            Ok(encrypted) => {
                object.insert("clientSecretEncrypted".into(), Value::String(encrypted));
            }
            Err(error) => {
                tracing::warn!(
                    server_code,
                    error = %error,
                    "dropped plaintext MCP OAuth client secret without an encrypted envelope"
                );
            }
        }
    }

    /// `POST /api/v1/mcp/servers/{serverCode}/oauth/authorize` core use case.
    ///
    /// Runs RFC 9728 → RFC 8414/OIDC → CIMD/DCR discovery when the server has
    /// no stored provider contract (or when the server URL changed), stores
    /// the discovered provider, then starts the shared external-account
    /// authorization session with the redirect URI used by the callback.
    pub async fn authorize_mcp_oauth(
        &self,
        user_code: &str,
        server_code: &str,
        requested_scopes: Vec<String>,
        reset_discovery: bool,
    ) -> Result<McpOAuthAuthorizeView, McpError> {
        let server = self.get_platform_server(server_code)?;
        if server.auth_kind != McpServerAuthKind::McpOAuth {
            return Err(McpError::OAuthNotConfigured);
        }
        let accounts = self.external_accounts()?;
        let provider_id = mcp_oauth_provider_id(&server.server_code);
        // Validate the explicit scope list before any discovery, DCR, stored
        // provider mutation or persistence. The same RFC 6749 token/count/length
        // validation helper is used by the external-account authorization flow.
        let explicit_scopes = match crate::application::external_account::normalize_requested_scopes(
            requested_scopes,
        ) {
            Ok(scopes) => scopes,
            Err(error) => return Err(McpError::OAuthScopeInvalid(error.to_string())),
        };
        // Configured authPayload scopes enter DCR/discovery too; validate them
        // with the same rules (they normally came from a manifest projection
        // which bypasses the HTTP create/update validation).
        let base_scopes = match crate::application::external_account::normalize_requested_scopes(
            payload_scopes(&server),
        ) {
            Ok(scopes) => scopes,
            Err(error) => return Err(McpError::OAuthScopeInvalid(error.to_string())),
        };

        // Reuse the persisted discovery + registered client for the same
        // server URL/auth kind; only an explicit reset (or a URL/auth change,
        // which already clears `auth_payload.oauth`) re-runs RFC 9728 / DCR.
        let persisted = if reset_discovery {
            None
        } else {
            self.stored_discovery(&server)
        };
        let stored = match persisted {
            Some(mut stored) => {
                let mut scopes: Vec<String> = stored
                    .provider_spec
                    .scopes
                    .iter()
                    .map(|scope| scope.id.clone())
                    .collect();
                // A step-up challenge may add scopes beyond the originally
                // discovered set: accept explicitly requested scopes (and the
                // configured authPayload scopes) without re-registering the
                // client. The registration itself stays untouched.
                for scope in explicit_scopes.iter().chain(base_scopes.iter()) {
                    if !scopes.contains(scope) {
                        scopes.push(scope.clone());
                        stored.provider_spec.scopes.push(ExternalScopeDescriptor {
                            id: scope.clone(),
                            name: scope.clone(),
                            description: None,
                        });
                    }
                }
                for scope in &base_scopes {
                    if !stored.provider_spec.default_scopes.contains(scope) {
                        stored.provider_spec.default_scopes.push(scope.clone());
                    }
                }
                stored.scopes_supported = scopes;
                stored
            }
            None => {
                let discovery_scopes = if explicit_scopes.is_empty() {
                    base_scopes.clone()
                } else {
                    explicit_scopes.clone()
                };
                let client_id_metadata_document =
                    payload_string(&server, "clientIdMetadataDocument");
                let preconfigured_client_id = payload_string(&server, "preconfiguredClientId");
                let preconfigured_client_secret =
                    match payload_string(&server, "preconfiguredClientSecretRef") {
                        Some(reference) => {
                            let variables = self
                                .variables
                                .platform_runtime_variables()
                                .map_err(|_| McpError::OAuthUnavailable)?;
                            variables
                                .into_iter()
                                .find(|variable| variable.key == reference)
                                .map(|variable| SecretValue::new(variable.value))
                        }
                        None => None,
                    };
                let token_endpoint_auth_method = preconfigured_client_secret
                    .as_ref()
                    .map(|_| "client_secret_post".to_owned());
                let discovery = accounts
                    .discover_mcp_oauth(&OAuth2McpDiscoveryRequest {
                        resource_url: server.url.clone(),
                        redirect_uris: vec![accounts.redirect_uri()],
                        client_name: Some(format!("Tron MCP: {}", server.name)),
                        scopes: discovery_scopes,
                        client_id_metadata_document,
                        preconfigured_client_id,
                        preconfigured_client_secret,
                        token_endpoint_auth_method,
                    })
                    .await
                    .map_err(|error| McpError::OAuthFailed(error.to_string()))?;

                let mut scopes: Vec<String> = Vec::new();
                for scope in &explicit_scopes {
                    push_unique(&mut scopes, scope);
                }
                for scope in &base_scopes {
                    push_unique(&mut scopes, scope);
                }
                for scope in &discovery.protected_resource.scopes_supported {
                    push_unique(&mut scopes, scope);
                }
                for scope in &discovery.authorization_server.scopes_supported {
                    push_unique(&mut scopes, scope);
                }
                let default_scopes = if base_scopes.is_empty() {
                    scopes.clone()
                } else {
                    base_scopes.clone()
                };
                let mut spec = discovery.provider_spec(
                    provider_id.clone(),
                    MCP_OAUTH_ACCOUNT_KIND,
                    server.name.clone(),
                    default_scopes,
                );
                spec.scopes = scopes
                    .iter()
                    .map(|scope| ExternalScopeDescriptor {
                        id: scope.clone(),
                        name: scope.clone(),
                        description: None,
                    })
                    .collect();

                let client_secret = spec.client_secret.take();
                let client_secret_encrypted = client_secret
                    .as_ref()
                    .map(|secret| self.encrypt_client_secret(&server.server_code, secret))
                    .transpose()?;
                StoredMcpOAuthDiscovery {
                    provider_spec: spec,
                    client_secret_encrypted,
                    registration_method: serde_json::to_value(discovery.client.method)
                        .ok()
                        .and_then(|value| value.as_str().map(str::to_owned))
                        .unwrap_or_default(),
                    discovered_at: current_timestamp(),
                    authorization_servers: discovery
                        .protected_resource
                        .authorization_servers
                        .clone(),
                    scopes_supported: scopes,
                }
            }
        };

        // Defense in depth: the persisted-discovery branch decrypts the client
        // secret into the in-memory provider spec for reuse. Never write that
        // plaintext back: strip it here and keep only the encrypted envelope
        // (re-encrypting if a legacy row somehow lacked an envelope).
        let mut stored = stored;
        let plaintext_secret = stored.provider_spec.client_secret.take();
        if let Some(secret) = plaintext_secret
            && stored.client_secret_encrypted.is_none()
        {
            stored.client_secret_encrypted =
                Some(self.encrypt_client_secret(&server.server_code, &secret)?);
        }
        let mut oauth_value =
            serde_json::to_value(&stored).map_err(|_| McpError::OAuthUnavailable)?;
        self.scrub_stored_oauth_secret(&server.server_code, &mut oauth_value);

        let mut payload = server
            .auth_payload
            .clone()
            .and_then(|payload| payload.as_object().cloned())
            .unwrap_or_default();
        payload.insert("oauth".into(), oauth_value);
        let updated = PlatformMcpServerRecord {
            auth_payload: Some(Value::Object(payload)),
            updated_at: current_timestamp(),
            ..server.clone()
        };
        self.repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .upsert_platform_server(&updated)?;
        // The provider snapshot is cached by runtime generation; a dynamic
        // provider change must drop it so start_authorization can resolve it.
        accounts.invalidate_runtime_snapshot().await;

        // A step-up reauthorization must merge what the existing account was
        // already granted; target that account explicitly so a narrower scope
        // request cannot silently drop earlier permissions.
        let target_account_code = accounts
            .list_accounts(user_code, PLATFORM_WORKSPACE_CODE)
            .await
            .ok()
            .and_then(|views| {
                views
                    .into_iter()
                    .filter(|view| view.provider_id == provider_id)
                    .min_by_key(|view| {
                        (
                            !view.is_default,
                            view.status
                                != crate::domain::external_account::ExternalAccountStatus::Connected,
                        )
                    })
                    .map(|view| view.account_code)
            });

        let session = accounts
            .start_authorization(
                user_code,
                PLATFORM_WORKSPACE_CODE,
                &provider_id,
                explicit_scopes,
                target_account_code.as_deref(),
            )
            .await
            .map_err(|error| McpError::OAuthFailed(error.to_string()))?;
        Ok(McpOAuthAuthorizeView {
            provider_id,
            account_kind: MCP_OAUTH_ACCOUNT_KIND.to_owned(),
            session_id: session.session_id,
            authorize_url: session.authorize_url,
            expires_at: session.expires_at,
        })
    }

    /// `GET /api/v1/mcp/servers/{serverCode}/oauth/status`.
    pub async fn mcp_oauth_status(
        &self,
        user_code: &str,
        server_code: &str,
    ) -> Result<McpOAuthStatusView, McpError> {
        let server = self.get_platform_server(server_code)?;
        let accounts = self.external_accounts()?;
        let provider_id = mcp_oauth_provider_id(&server.server_code);
        let views = accounts
            .list_accounts(user_code, PLATFORM_WORKSPACE_CODE)
            .await
            .map_err(|error| McpError::OAuthFailed(error.to_string()))?;
        Ok(oauth_status_from_accounts(
            &provider_id,
            views.iter().filter(|view| view.provider_id == provider_id),
        ))
    }

    /// Status view for every MCP OAuth server among `servers`, loaded with a
    /// single account listing. Best effort: lookup failures yield `None`.
    pub async fn mcp_oauth_status_map(
        &self,
        user_code: &str,
        servers: &[PlatformMcpServerRecord],
    ) -> BTreeMap<String, McpOAuthStatusView> {
        let mut map = BTreeMap::new();
        if !servers
            .iter()
            .any(|server| server.auth_kind == McpServerAuthKind::McpOAuth)
        {
            return map;
        }
        let Ok(accounts) = self.external_accounts() else {
            return map;
        };
        let Ok(views) = accounts
            .list_accounts(user_code, PLATFORM_WORKSPACE_CODE)
            .await
        else {
            return map;
        };
        for server in servers {
            if server.auth_kind != McpServerAuthKind::McpOAuth {
                continue;
            }
            let provider_id = mcp_oauth_provider_id(&server.server_code);
            let view = oauth_status_from_accounts(
                &provider_id,
                views.iter().filter(|view| view.provider_id == provider_id),
            );
            map.insert(server.server_code.clone(), view);
        }
        map
    }

    /// `POST /api/v1/mcp/servers/{serverCode}/oauth/disconnect`.
    pub async fn disconnect_mcp_oauth(
        &self,
        user_code: &str,
        server_code: &str,
        force: bool,
    ) -> Result<McpOAuthDisconnectView, McpError> {
        let server = self.get_platform_server(server_code)?;
        let accounts = self.external_accounts()?;
        let provider_id = mcp_oauth_provider_id(&server.server_code);
        let views = accounts
            .list_accounts(user_code, PLATFORM_WORKSPACE_CODE)
            .await
            .map_err(|error| McpError::OAuthFailed(error.to_string()))?;
        let account = views
            .iter()
            .find(|view| view.provider_id == provider_id && view.is_default)
            .or_else(|| views.iter().find(|view| view.provider_id == provider_id));
        let Some(account) = account else {
            return Ok(McpOAuthDisconnectView {
                provider_id,
                disconnected: false,
            });
        };
        accounts
            .disconnect(
                user_code,
                PLATFORM_WORKSPACE_CODE,
                &account.account_code,
                force,
            )
            .await
            .map_err(|error| McpError::OAuthFailed(error.to_string()))?;
        Ok(McpOAuthDisconnectView {
            provider_id,
            disconnected: true,
        })
    }

    /// Best-effort cleanup when an MCP OAuth server is deleted: remove the
    /// connected account(s) bound to its provider id so no ciphertext lingers.
    pub async fn disconnect_mcp_oauth_accounts_best_effort(
        &self,
        user_code: &str,
        server_code: &str,
    ) {
        let Ok(accounts) = self.external_accounts() else {
            return;
        };
        let provider_id = mcp_oauth_provider_id(server_code);
        let Ok(views) = accounts
            .list_accounts(user_code, PLATFORM_WORKSPACE_CODE)
            .await
        else {
            return;
        };
        for view in views
            .into_iter()
            .filter(|view| view.provider_id == provider_id)
        {
            if let Err(error) = accounts
                .disconnect(user_code, PLATFORM_WORKSPACE_CODE, &view.account_code, true)
                .await
            {
                tracing::warn!(
                    server_code,
                    error = %error,
                    "failed to remove MCP OAuth account after server deletion"
                );
            }
        }
    }
}

fn oauth_status_from_accounts<'a>(
    provider_id: &str,
    accounts: impl Iterator<Item = &'a crate::application::external_account::ExternalAccountView>,
) -> McpOAuthStatusView {
    let accounts: Vec<_> = accounts.collect();
    let account = accounts
        .iter()
        .find(|view| {
            view.is_default
                && view.status == crate::domain::external_account::ExternalAccountStatus::Connected
        })
        .or_else(|| accounts.first());
    let status = account.map(|view| match view.status {
        crate::domain::external_account::ExternalAccountStatus::Connected => "connected",
        crate::domain::external_account::ExternalAccountStatus::AuthRequired => "auth_required",
        crate::domain::external_account::ExternalAccountStatus::Revoked => "revoked",
    });
    McpOAuthStatusView {
        provider_id: provider_id.to_owned(),
        account_kind: MCP_OAUTH_ACCOUNT_KIND.to_owned(),
        authorized: status == Some("connected"),
        account_code: account.map(|view| view.account_code.clone()),
        status: status.map(str::to_owned),
        granted_scopes: account
            .map(|view| view.granted_scopes.clone())
            .unwrap_or_default(),
        last_error: account.and_then(|view| view.last_error.clone()),
    }
}
