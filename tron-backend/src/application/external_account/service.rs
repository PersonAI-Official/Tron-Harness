//! External account use cases: provider catalog, browser authorization,
//! encrypted storage, single-flight token refresh and run-scoped leases.
//!
//! The service never hands out refresh tokens. Access tokens leave the
//! service only as short-lived [`ExternalCredentialLease`] values requested by
//! capability packs through the broker.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
};

use eliteforge_agent_external_account::{
    ExternalAccountGrant, ExternalAccountSummary, ExternalCredentialLease,
    ExternalCredentialRequest, ExternalScopeDescriptor, OAuth2BeginRequest, OAuth2ExchangeRequest,
    OAuth2McpDiscovery, OAuth2McpDiscoveryRequest, OAuth2ProviderSpec, OAuth2RefreshRequest,
    OAuth2RevokeRequest, SecretValue,
};
use serde::Serialize;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{
    application::{
        external_account::{
            ExternalAccountCatalogProvider, ExternalAccountCatalogSnapshot,
            ExternalAccountRegistry, ExternalAccountRuntimeSource, RegisteredProvider,
            SqliteExternalAccountStore,
        },
        variable::VariableCipher,
    },
    domain::{
        external_account::{
            AUTHORIZATION_SESSION_TTL_MILLIS, CredentialsEncrypt, EXTERNAL_ACCOUNT_CODE_PREFIX,
            EXTERNAL_ACCOUNT_SESSION_CODE_PREFIX, ExternalAccount, ExternalAccountAuthSession,
            ExternalAccountCredentials, ExternalAccountDraft, ExternalAccountIdentity,
            ExternalAccountProviderCredentialsRecord, ExternalAccountServiceError,
            ExternalAccountSessionStatus, ExternalAccountStatus, ExternalAccountStore,
            PLATFORM_WORKSPACE_CODE, provider_client_encryption_aad, session_encryption_aad,
        },
        variable::EncryptedVariableValue,
    },
    shared::id::IdGenerator,
};

pub const OAUTH_CALLBACK_PATH: &str = "/api/v1/external-accounts/oauth/callback";
const ENVELOPE_PREFIX: &str = "enc:v1:";
const DEFAULT_TOKEN_TYPE: &str = "Bearer";
/// Finished authorization sessions are pruned after one day.
const SESSION_RETENTION_MILLIS: i64 = 24 * 60 * 60 * 1000;

fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

/// Where the browser returns after the provider authorization.
#[derive(Clone)]
pub struct ExternalAccountRedirectConfig {
    /// Port of the main HTTP listener. Desktop builds redirect to loopback.
    pub http_port: u16,
    /// Live remote-access settings; `publicBaseUrl` is the public origin of a
    /// web deployment when configured.
    pub remote_access: Arc<std::sync::RwLock<crate::config::RemoteAccessConfig>>,
}

impl ExternalAccountRedirectConfig {
    pub fn redirect_uri(&self) -> String {
        let public = self
            .remote_access
            .read()
            .ok()
            .and_then(|config| {
                let value = config.public_base_url.trim();
                (!value.is_empty()).then(|| value.trim_end_matches('/').to_owned())
            })
            .filter(|value| !value.is_empty());
        let origin = public.unwrap_or_else(|| format!("http://127.0.0.1:{}", self.http_port));
        format!("{origin}{OAUTH_CALLBACK_PATH}")
    }
}

/// How a browser callback ended; the HTTP adapter renders the matching page.
#[derive(Debug)]
pub enum OAuthCallbackOutcome {
    Completed(ExternalAccountView),
    Failed(String),
    Expired,
    /// Unknown or already consumed `state`; no session is reported.
    Rejected,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountRequiredPackView {
    pub pack_id: String,
    pub pack_name: String,
    pub scopes: Vec<String>,
    pub required: bool,
}

/// Where a provider's OAuth2 client credentials currently come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ExternalAccountCredentialSource {
    HostVault,
    Environment,
    Managed,
    Unconfigured,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountProviderView {
    pub provider_id: String,
    pub account_kind: String,
    pub display_name: String,
    pub pack_id: String,
    pub pack_name: String,
    pub engine_ready: bool,
    /// True for a synthesized entry: the pack that declared this provider is
    /// disabled or uninstalled and only residual accounts keep it visible.
    pub orphan: bool,
    pub scopes: Vec<ExternalScopeDescriptor>,
    pub required_by_packs: Vec<ExternalAccountRequiredPackView>,
    pub client_credentials_configured: bool,
    pub client_id: Option<String>,
    pub has_client_secret: bool,
    pub client_secret_required: bool,
    pub client_credentials_source: ExternalAccountCredentialSource,
    pub redirect_uri: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountUsedByPackView {
    pub pack_id: String,
    pub pack_name: String,
}

/// Redacted account description. No credential material is ever included.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountView {
    pub account_code: String,
    pub account_kind: String,
    pub provider_id: String,
    pub display_name: String,
    pub display_label: String,
    pub is_default: bool,
    pub status: ExternalAccountStatus,
    pub granted_scopes: Vec<String>,
    pub last_error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub used_by_packs: Vec<ExternalAccountUsedByPackView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountAuthorizationSessionView {
    pub session_id: String,
    pub authorize_url: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountAuthorizationStateView {
    pub session_id: String,
    pub status: ExternalAccountSessionStatus,
    pub account: Option<ExternalAccountView>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalAccountDisconnectView {
    pub account_code: String,
    pub disconnected: bool,
}

/// Read-only result of evaluating whether an owner can use an external account
/// for one account kind/provider without touching the network or refreshing
/// any token. Mirrors the MCP readiness states so callers can map it directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalAccountReadinessStatus {
    Ready,
    /// The provider's OAuth client is not configured (or the provider is not declared).
    OAuthClientRequired,
    AccountNotConnected,
    MissingScopes,
    ReauthRequired,
}

/// A read-only readiness snapshot of the owner's account for one provider.
#[derive(Debug, Clone)]
pub struct ExternalAccountReadiness {
    pub status: ExternalAccountReadinessStatus,
    pub account_kind: String,
    pub provider_id: Option<String>,
    pub provider_name: Option<String>,
    pub missing_scopes: Vec<String>,
}

/// Event emitted asynchronously after a browser OAuth callback stored an
/// account. Consumers (for example the MCP auto health check) must not block
/// the callback response.
#[derive(Debug, Clone)]
pub struct AccountAuthorizedEvent {
    pub account_code: String,
    pub owner_user_code: String,
    pub workspace_code: String,
    pub account_kind: String,
    pub provider_id: String,
    pub is_default: bool,
    /// Locale of the browser callback request, so follow-up notices are
    /// localized consistently.
    pub locale: String,
}

type AccountAuthorizedCallback = Arc<dyn Fn(AccountAuthorizedEvent) + Send + Sync>;

#[derive(Clone)]
pub struct ExternalAccountService {
    store: Arc<dyn ExternalAccountStore>,
    cipher: Arc<dyn VariableCipher>,
    ids: Arc<dyn IdGenerator>,
    registry: ExternalAccountRegistry,
    redirect: ExternalAccountRedirectConfig,
    /// One refresh lock per account code; concurrent callers of the same
    /// account wait for one token rotation.
    refresh_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    /// Callbacks invoked asynchronously after a successful OAuth callback.
    authorized_callbacks: Arc<Mutex<Vec<AccountAuthorizedCallback>>>,
}

impl ExternalAccountService {
    pub fn connect(
        database_url: &str,
        cipher: Arc<dyn VariableCipher>,
        ids: Arc<dyn IdGenerator>,
        redirect: ExternalAccountRedirectConfig,
        runtime: Arc<dyn ExternalAccountRuntimeSource>,
    ) -> Result<Self, ExternalAccountServiceError> {
        let store = SqliteExternalAccountStore::open(database_url)?;
        Ok(Self {
            store: Arc::new(store),
            cipher,
            ids,
            registry: ExternalAccountRegistry::new(runtime),
            redirect,
            refresh_locks: Arc::new(Mutex::new(HashMap::new())),
            authorized_callbacks: Arc::new(Mutex::new(Vec::new())),
        })
    }

    /// Registers a listener that runs after a browser OAuth callback saved an
    /// account. Callbacks run on a separate task so the callback page never
    /// waits on follow-up work (auto health checks, notices).
    pub fn on_account_authorized(
        &self,
        callback: Arc<dyn Fn(AccountAuthorizedEvent) + Send + Sync>,
    ) {
        if let Ok(mut callbacks) = self.authorized_callbacks.lock() {
            callbacks.push(callback);
        }
    }

    fn dispatch_account_authorized(&self, event: AccountAuthorizedEvent) {
        let callbacks = match self.authorized_callbacks.lock() {
            Ok(callbacks) => callbacks.clone(),
            Err(_) => return,
        };
        if callbacks.is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for callback in callbacks {
                    callback(event.clone());
                }
            });
        } else {
            for callback in callbacks {
                callback(event.clone());
            }
        }
    }

    /// Path of the public OAuth2 callback relative to the HTTP origin.
    pub fn oauth_callback_path(&self) -> &'static str {
        OAUTH_CALLBACK_PATH
    }

    /// Redirect URI the OAuth2 engine must use for this host.
    pub fn redirect_uri(&self) -> String {
        self.redirect.redirect_uri()
    }

    /// Runs the framework OAuth 2.1 MCP discovery flow (RFC 9728 protected
    /// resource metadata → RFC 8414/OIDC authorization server metadata →
    /// CIMD / RFC 7591 DCR / preconfigured client) using the effective OAuth2
    /// engine.
    pub async fn discover_mcp_oauth(
        &self,
        request: &OAuth2McpDiscoveryRequest,
    ) -> Result<OAuth2McpDiscovery, ExternalAccountServiceError> {
        let snapshot = self.registry.current().await?;
        let engine = snapshot
            .engine_for("")
            .ok_or(ExternalAccountServiceError::EngineNotInstalled)?;
        engine
            .discover_mcp_oauth(request)
            .await
            .map_err(ExternalAccountServiceError::from)
    }

    /// Drop the cached provider/engine snapshot after dynamic MCP OAuth
    /// providers changed.
    pub async fn invalidate_runtime_snapshot(&self) {
        self.registry.invalidate().await;
    }

    /// OAuth2 providers declared by enabled packs, followed by one synthesized
    /// entry per `(account_kind, provider_id)` of the caller's connected
    /// accounts that no enabled pack declares any more. Those orphan entries
    /// keep disabled or uninstalled account packs visible so the residual
    /// accounts can still be disconnected.
    pub async fn list_providers(
        &self,
        user_code: &str,
        workspace_code: &str,
    ) -> Result<Vec<ExternalAccountProviderView>, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let catalog = self.registry.catalog().await?;
        let stored_credentials: HashMap<String, ExternalAccountProviderCredentialsRecord> = self
            .store
            .list_provider_credentials()?
            .into_iter()
            .map(|record| (record.provider_id.clone(), record))
            .collect();
        let redirect_uri = self.redirect.redirect_uri();
        let mut providers: Vec<ExternalAccountProviderView> = catalog
            .providers
            .iter()
            .map(|provider| {
                provider_view(
                    catalog.as_ref(),
                    provider,
                    stored_credentials.get(&provider.spec.id),
                    &redirect_uri,
                )
            })
            .collect();
        let accounts = self
            .store
            .list_accounts(user_code, &lookup_scopes(workspace_code))?;
        let mut orphans = BTreeSet::new();
        for account in &accounts {
            // Provider ids are the registry key; an active provider with the
            // same id always wins so the list never repeats a provider.
            if catalog.provider(&account.provider_id).is_none() {
                orphans.insert((account.account_kind.clone(), account.provider_id.clone()));
            }
        }
        providers.extend(orphans.into_iter().map(|(account_kind, provider_id)| {
            orphan_provider_view(provider_id, account_kind, &redirect_uri)
        }));
        Ok(providers)
    }

    /// Saves host-managed OAuth2 client credentials for a pack-declared provider.
    /// Secrets are encrypted via `VariableCipher` (AES-256-GCM, AAD bound to
    /// `provider_id`) and never returned in responses.
    pub async fn save_provider_credentials(
        &self,
        user_code: &str,
        provider_id: &str,
        client_id: &str,
        client_secret: Option<String>,
    ) -> Result<ExternalAccountProviderView, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let provider_id = provider_id.trim();
        let catalog = self.registry.catalog().await?;
        let provider = catalog
            .provider(provider_id)
            .ok_or(ExternalAccountServiceError::ProviderNotFound)?
            .clone();
        if !provider.spec.client_id.trim().is_empty() {
            return Err(ExternalAccountServiceError::InvalidRequest(
                "credentials for this provider are managed automatically".into(),
            ));
        }
        let client_id = client_id.trim();
        if client_id.is_empty() {
            return Err(ExternalAccountServiceError::InvalidRequest(
                "clientId is required".into(),
            ));
        }
        if client_id.len() > 512 || client_id.chars().any(char::is_whitespace) {
            return Err(ExternalAccountServiceError::InvalidRequest(
                "clientId is invalid".into(),
            ));
        }
        let existing = self.store.find_provider_credentials(provider_id)?;
        let incoming_secret = client_secret
            .map(Zeroizing::new)
            .filter(|value| !value.trim().is_empty());
        let client_secret_encrypted = match incoming_secret {
            Some(secret) => {
                let trimmed = secret.trim();
                if trimmed.len() > 4096 {
                    return Err(ExternalAccountServiceError::InvalidRequest(
                        "clientSecret exceeds maximum length".into(),
                    ));
                }
                Some(self.encrypt(
                    trimmed,
                    provider_client_encryption_aad(provider_id).as_bytes(),
                )?)
            }
            None => existing
                .as_ref()
                .and_then(|record| record.client_secret_encrypted.clone()),
        };
        if provider.spec.client_secret_required && client_secret_encrypted.is_none() {
            return Err(ExternalAccountServiceError::InvalidRequest(
                "clientSecret is required for this provider".into(),
            ));
        }
        let record = ExternalAccountProviderCredentialsRecord {
            provider_id: provider_id.to_owned(),
            client_id: client_id.to_owned(),
            client_secret_encrypted,
            updated_at: now_millis(),
        };
        self.store.upsert_provider_credentials(&record)?;
        Ok(provider_view(
            catalog.as_ref(),
            &provider,
            Some(&record),
            &self.redirect.redirect_uri(),
        ))
    }

    /// Removes host-managed OAuth2 client credentials stored for a provider.
    pub async fn clear_provider_credentials(
        &self,
        user_code: &str,
        provider_id: &str,
    ) -> Result<ExternalAccountProviderView, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let provider_id = provider_id.trim();
        let catalog = self.registry.catalog().await?;
        let provider = catalog.provider(provider_id).cloned();
        if let Some(provider_ref) = provider.as_ref()
            && !provider_ref.spec.client_id.trim().is_empty()
        {
            return Err(ExternalAccountServiceError::InvalidRequest(
                "credentials for this provider are managed automatically".into(),
            ));
        }
        let deleted = self.store.delete_provider_credentials(provider_id)?;
        let redirect_uri = self.redirect.redirect_uri();
        match provider {
            Some(provider) => Ok(provider_view(
                catalog.as_ref(),
                &provider,
                None,
                &redirect_uri,
            )),
            None if deleted => Ok(orphan_provider_view(
                provider_id.to_owned(),
                provider_id.to_owned(),
                &redirect_uri,
            )),
            None => Err(ExternalAccountServiceError::ProviderNotFound),
        }
    }

    /// Redacted accounts of one owner inside a workspace.
    pub async fn list_accounts(
        &self,
        user_code: &str,
        workspace_code: &str,
    ) -> Result<Vec<ExternalAccountView>, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let accounts = self
            .store
            .list_accounts(user_code, &lookup_scopes(workspace_code))?;
        // Pack names are cosmetic here; an unavailable runtime lists accounts
        // without consumers instead of failing the page.
        let catalog = self.registry.catalog().await.ok();
        Ok(accounts
            .into_iter()
            .map(|account| account_view(catalog.as_deref(), &account))
            .collect())
    }

    /// Connected accounts of one kind for the Framework broker.
    pub async fn list_account_summaries(
        &self,
        user_code: &str,
        workspace_code: &str,
        account_kind: &str,
    ) -> Result<Vec<ExternalAccountSummary>, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let catalog = self.registry.catalog().await.ok();
        Ok(self
            .store
            .list_accounts(user_code, &lookup_scopes(workspace_code))?
            .into_iter()
            .filter(|account| account.account_kind == account_kind)
            .map(|account| ExternalAccountSummary {
                account_code: account.account_code.clone(),
                account_kind: account.account_kind.clone(),
                display_name: provider_display_name(catalog.as_deref(), &account.provider_id),
                display_label: account.display_label.clone(),
                is_default: account.is_default,
                status: account.status.storage_value().to_ascii_lowercase(),
            })
            .collect())
    }

    /// Provider id that declares one account kind, when an enabled pack or an
    /// MCP OAuth discovery contributes one. Used to address authorization and
    /// step-up prompts at the provider level.
    pub async fn provider_id_for_account_kind(&self, account_kind: &str) -> Option<String> {
        let catalog = self.registry.catalog().await.ok()?;
        catalog
            .providers
            .iter()
            .find(|provider| provider.spec.account_kind == account_kind)
            .map(|provider| provider.spec.id.clone())
    }

    /// Read-only readiness of the owner's account for one account kind (and an
    /// optional provider id). Never connects to the provider, refreshes a token
    /// or writes credentials: it only inspects the current catalog and stored
    /// account rows, so MCP callers may use it as a pure local gate.
    pub async fn evaluate_account_readiness(
        &self,
        user_code: &str,
        workspace_code: &str,
        account_kind: &str,
        provider_id: Option<&str>,
        required_scopes: &[String],
    ) -> ExternalAccountReadiness {
        let account_kind = account_kind.trim().to_owned();
        let mut readiness = ExternalAccountReadiness {
            status: ExternalAccountReadinessStatus::AccountNotConnected,
            account_kind: account_kind.clone(),
            provider_id: provider_id
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned),
            provider_name: None,
            missing_scopes: Vec::new(),
        };
        let owner = user_code.trim();
        if owner.is_empty() || account_kind.is_empty() {
            return readiness;
        }
        let requested_provider = readiness.provider_id.clone();
        let providers = match self.list_providers(owner, workspace_code).await {
            Ok(providers) => providers,
            Err(error) => {
                tracing::warn!(
                    %error,
                    account_kind = %account_kind,
                    "external account readiness provider lookup failed"
                );
                return readiness;
            }
        };
        let provider = match requested_provider.as_deref() {
            Some(id) => providers.iter().find(|provider| provider.provider_id == id),
            None => providers
                .iter()
                .find(|provider| provider.account_kind == account_kind),
        };
        let Some(provider) = provider else {
            // No enabled pack (or MCP OAuth discovery) declares this provider
            // yet: its OAuth client has to be configured/registered first.
            readiness.status = ExternalAccountReadinessStatus::OAuthClientRequired;
            return readiness;
        };
        readiness.provider_id = Some(provider.provider_id.clone());
        readiness.provider_name = Some(provider.display_name.clone());
        if !provider.engine_ready {
            // A residual account/provider may survive while the OAuth2 engine
            // capability pack is disabled; never report Ready without a usable
            // engine to refresh its credentials.
            readiness.status = ExternalAccountReadinessStatus::OAuthClientRequired;
            return readiness;
        }
        if !provider.client_credentials_configured {
            readiness.status = ExternalAccountReadinessStatus::OAuthClientRequired;
            return readiness;
        }
        let accounts = match self.list_accounts(owner, workspace_code).await {
            Ok(accounts) => accounts,
            Err(error) => {
                tracing::warn!(
                    %error,
                    account_kind = %account_kind,
                    "external account readiness account lookup failed"
                );
                return readiness;
            }
        };
        let matching: Vec<&ExternalAccountView> = accounts
            .iter()
            .filter(|account| {
                account.account_kind == account_kind
                    && requested_provider
                        .as_deref()
                        .is_none_or(|id| account.provider_id == id)
            })
            .collect();
        let required: Vec<&str> = required_scopes
            .iter()
            .map(|scope| scope.trim())
            .filter(|scope| !scope.is_empty())
            .collect();
        let missing_scopes = |account: &ExternalAccountView| -> Vec<String> {
            required
                .iter()
                .filter(|scope| {
                    !account
                        .granted_scopes
                        .iter()
                        .any(|granted| granted == *scope)
                })
                .map(|scope| (*scope).to_owned())
                .collect()
        };
        let connected: Vec<&ExternalAccountView> = matching
            .iter()
            .copied()
            .filter(|account| account.status == ExternalAccountStatus::Connected)
            .collect();
        // Any connected account covering every required scope makes the server
        // usable; prefer the default one when several qualify.
        if connected
            .iter()
            .copied()
            .any(|account| missing_scopes(account).is_empty())
        {
            readiness.status = ExternalAccountReadinessStatus::Ready;
            return readiness;
        }
        if let Some(account) = connected
            .iter()
            .copied()
            .min_by_key(|account| (missing_scopes(account).len(), !account.is_default))
        {
            readiness.missing_scopes = missing_scopes(account);
            readiness.status = ExternalAccountReadinessStatus::MissingScopes;
            return readiness;
        }
        if !matching.is_empty() {
            readiness.status = ExternalAccountReadinessStatus::ReauthRequired;
            return readiness;
        }
        readiness.status = ExternalAccountReadinessStatus::AccountNotConnected;
        readiness
    }

    /// Starts a browser authorization: merges the scopes every enabled
    /// consumer needs, builds the authorize URL and stores only the hash of
    /// the one-time state together with the encrypted PKCE verifier.
    pub async fn start_authorization(
        &self,
        user_code: &str,
        workspace_code: &str,
        provider_id: &str,
        requested_scopes: Vec<String>,
        target_account_code: Option<&str>,
    ) -> Result<ExternalAccountAuthorizationSessionView, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let workspace_code = normalize_workspace(workspace_code);
        let (provider, engine) = self.registry.provider_with_engine(provider_id).await?;
        let resolved_spec = self.resolve_provider_spec(&provider)?;
        let scopes = self
            .requested_scopes(
                user_code,
                &workspace_code,
                &provider,
                requested_scopes,
                target_account_code,
            )
            .await?;
        let now = now_millis();
        let redirect_uri = self.redirect.redirect_uri();
        let begin = engine
            .begin_authorize(&OAuth2BeginRequest {
                provider: resolved_spec,
                redirect_uri: redirect_uri.clone(),
                scopes: scopes.clone(),
                state: None,
                resource: provider.resource.clone(),
            })
            .await
            .map_err(ExternalAccountServiceError::from)?;
        let session_id = format!("{EXTERNAL_ACCOUNT_SESSION_CODE_PREFIX}-{}", self.next_id()?);
        let ephemeral_encrypted = self.encrypt(
            begin.pkce_verifier.expose(),
            session_encryption_aad(&session_id).as_bytes(),
        )?;
        let session = ExternalAccountAuthSession {
            session_id: session_id.clone(),
            state_hash: sha256_hex(&begin.state),
            workspace_code,
            owner_user_code: user_code.to_owned(),
            account_kind: provider.spec.account_kind.clone(),
            provider_id: provider.spec.id.clone(),
            target_account_code: target_account_code
                .filter(|code| !code.trim().is_empty())
                .map(str::to_owned),
            redirect_uri,
            requested_scopes: scopes,
            ephemeral_encrypted: Some(ephemeral_encrypted),
            status: ExternalAccountSessionStatus::Pending,
            result_account_code: None,
            error_message: None,
            expires_at: now + AUTHORIZATION_SESSION_TTL_MILLIS,
            created_at: now,
            updated_at: now,
        };
        if let Err(error) = self.store.prune_sessions(now - SESSION_RETENTION_MILLIS) {
            tracing::warn!(%error, "authorization session pruning failed");
        }
        self.store.insert_session(&session)?;
        Ok(ExternalAccountAuthorizationSessionView {
            session_id,
            authorize_url: begin.authorize_url,
            expires_at: session.expires_at,
        })
    }

    /// Session state for the polling client that started it.
    pub async fn authorization_state(
        &self,
        user_code: &str,
        session_id: &str,
    ) -> Result<ExternalAccountAuthorizationStateView, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let session = self
            .store
            .find_session(session_id)?
            .filter(|session| session.owner_user_code == user_code)
            .ok_or(ExternalAccountServiceError::SessionNotFound)?;
        let now = now_millis();
        let status = session.reported_status(now);
        let account = match (&status, &session.result_account_code) {
            (ExternalAccountSessionStatus::Completed, Some(code)) => {
                self.store
                    .find_account(user_code, &lookup_scopes(&session.workspace_code), code)?
            }
            _ => None,
        };
        let catalog = self.registry.catalog().await.ok();
        Ok(ExternalAccountAuthorizationStateView {
            session_id: session.session_id,
            status,
            account: account.map(|account| account_view(catalog.as_deref(), &account)),
            error_message: session.error_message,
        })
    }

    /// Consumes the one-time state, exchanges the code and stores the grant.
    ///
    /// Kept for callers without a request locale; delegates to the localized
    /// variant with the documented zh-CN default.
    pub async fn handle_oauth_callback(
        &self,
        state: Option<&str>,
        code: Option<&str>,
        error: Option<&str>,
        error_description: Option<&str>,
    ) -> OAuthCallbackOutcome {
        self.handle_oauth_callback_with_locale(
            state,
            code,
            error,
            error_description,
            tron_i18n::DEFAULT_LOCALE.as_str(),
        )
        .await
    }

    /// Localized callback entry point. `locale` travels with the
    /// `on_account_authorized` event so follow-up health checks and notices use
    /// the same language as the browser request that completed authorization.
    pub async fn handle_oauth_callback_with_locale(
        &self,
        state: Option<&str>,
        code: Option<&str>,
        error: Option<&str>,
        error_description: Option<&str>,
        locale: &str,
    ) -> OAuthCallbackOutcome {
        let Some(state) = state.filter(|state| !state.trim().is_empty()) else {
            return OAuthCallbackOutcome::Rejected;
        };
        let now = now_millis();
        let session = match self.store.consume_session(&sha256_hex(state), now) {
            Ok(session) => session,
            Err(ExternalAccountServiceError::SessionExpired) => {
                return OAuthCallbackOutcome::Expired;
            }
            Err(_) => return OAuthCallbackOutcome::Rejected,
        };
        if let Some(description) = error_description.filter(|value| !value.trim().is_empty()) {
            return self.fail_callback(&session, description, now).await;
        }
        if let Some(error) = error.filter(|value| !value.trim().is_empty()) {
            return self.fail_callback(&session, error, now).await;
        }
        let exchanged = async {
            let (provider, engine) = self
                .registry
                .provider_with_engine(&session.provider_id)
                .await?;
            let resolved_spec = self.resolve_provider_spec(&provider)?;
            let verifier = self.decrypt(
                session
                    .ephemeral_encrypted
                    .as_deref()
                    .ok_or(ExternalAccountServiceError::SessionRejected)?,
                session_encryption_aad(&session.session_id).as_bytes(),
            )?;
            let code = code
                .filter(|code| !code.trim().is_empty())
                .ok_or_else(|| {
                    ExternalAccountServiceError::InvalidRequest(
                        "authorization code is missing".into(),
                    )
                })?
                .to_owned();
            let grant = engine
                .exchange_code(&OAuth2ExchangeRequest {
                    provider: resolved_spec,
                    code,
                    pkce_verifier: SecretValue::new(verifier),
                    redirect_uri: session.redirect_uri.clone(),
                    resource: provider.resource.clone(),
                })
                .await
                .map_err(ExternalAccountServiceError::from)?;
            if grant.account_kind != session.account_kind {
                return Err(ExternalAccountServiceError::InvalidRequest(format!(
                    "provider returned a {} account for a {} authorization",
                    grant.account_kind, session.account_kind
                )));
            }
            Ok::<_, ExternalAccountServiceError>(grant)
        }
        .await;
        let grant = match exchanged {
            Ok(grant) => grant,
            Err(error) => return self.fail_callback(&session, &error.to_string(), now).await,
        };
        let new_code = match self.next_id() {
            Ok(id) => format!("{EXTERNAL_ACCOUNT_CODE_PREFIX}-{id}"),
            Err(error) => return self.fail_callback(&session, &error.to_string(), now).await,
        };
        let account = self.store.complete_session(
            &session,
            &self.account_draft(&session, &grant),
            &new_code,
            self.credential_encryptor(grant),
            now,
        );
        match account {
            Ok(account) => {
                let catalog = self.registry.catalog().await.ok();
                let view = account_view(catalog.as_deref(), &account);
                // Follow-up work (auto health checks, notices) is dispatched on
                // a separate task: the callback page must not wait on it.
                self.dispatch_account_authorized(AccountAuthorizedEvent {
                    account_code: account.account_code.clone(),
                    owner_user_code: account.owner_user_code.clone(),
                    workspace_code: account.workspace_code.clone(),
                    account_kind: account.account_kind.clone(),
                    provider_id: account.provider_id.clone(),
                    is_default: account.is_default,
                    locale: locale.to_owned(),
                });
                OAuthCallbackOutcome::Completed(view)
            }
            Err(error) => {
                let _ = self
                    .store
                    .fail_session(&session.session_id, &error.to_string(), now);
                OAuthCallbackOutcome::Failed(error.to_string())
            }
        }
    }

    pub async fn set_default(
        &self,
        user_code: &str,
        workspace_code: &str,
        account_code: &str,
    ) -> Result<ExternalAccountView, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let workspace_code = normalize_workspace(workspace_code);
        let account =
            self.store
                .set_default(user_code, &workspace_code, account_code, now_millis())?;
        let catalog = self.registry.catalog().await.ok();
        Ok(account_view(catalog.as_deref(), &account))
    }

    /// Revokes the grant at the provider when possible, then deletes the
    /// record. Without `force` a failed revocation keeps the account.
    pub async fn disconnect(
        &self,
        user_code: &str,
        workspace_code: &str,
        account_code: &str,
        force: bool,
    ) -> Result<ExternalAccountDisconnectView, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let workspace_code = normalize_workspace(workspace_code);
        let account = self
            .store
            .find_account(user_code, &lookup_scopes(&workspace_code), account_code)?
            .ok_or(ExternalAccountServiceError::AccountNotFound)?;
        if let Some(failure) = self.revoke(&account).await {
            if !force {
                return Err(ExternalAccountServiceError::RevokeFailed {
                    account_code: account.account_code.clone(),
                    source: Box::new(failure),
                });
            }
            tracing::warn!(
                account_code = %account.account_code,
                kind = failure.kind(),
                "forced disconnect skipped provider revocation"
            );
        }
        // Delete inside the scope the account lives in: a platform account
        // found through a workspace lookup would otherwise survive.
        self.store
            .delete_account(user_code, &account.workspace_code, &account.account_code)?;
        Ok(ExternalAccountDisconnectView {
            account_code: account.account_code,
            disconnected: true,
        })
    }

    /// Issues a short-lived access token after ownership, scope and state
    /// checks. Expiring or forced requests rotate the token under a
    /// per-account lock.
    pub async fn acquire_credential(
        &self,
        user_code: &str,
        workspace_code: &str,
        request: &ExternalCredentialRequest,
    ) -> Result<ExternalCredentialLease, ExternalAccountServiceError> {
        require_owner(user_code)?;
        let scopes = lookup_scopes(workspace_code);
        let now = now_millis();
        let account = match request
            .account_code
            .as_deref()
            .filter(|code| !code.trim().is_empty())
        {
            Some(code) => self
                .store
                .find_account(user_code, &scopes, code)?
                .ok_or(ExternalAccountServiceError::AccountNotFound)?,
            None => self
                .store
                .find_account_of_kind(user_code, &scopes, &request.account_kind)?
                .ok_or(ExternalAccountServiceError::NotConnected {
                    account_kind: request.account_kind.clone(),
                })?,
        };
        if account.account_kind != request.account_kind {
            return Err(ExternalAccountServiceError::InvalidRequest(format!(
                "account {} is a {} account",
                account.account_code, account.account_kind
            )));
        }
        let missing: Vec<String> = request
            .scopes
            .iter()
            .filter(|scope| !account.granted_scopes.contains(scope))
            .cloned()
            .collect();
        if !missing.is_empty() {
            return Err(ExternalAccountServiceError::InsufficientScopes {
                account_kind: account.account_kind.clone(),
                missing_scopes: missing,
            });
        }
        check_usable(&account)?;
        if !request.force_refresh && account.access_token_usable(now) {
            let credentials = self.decrypt_account(&account)?;
            return Ok(lease(&account, &credentials));
        }
        self.refresh_account(user_code, &scopes, &account, request)
            .await
    }

    async fn refresh_account(
        &self,
        user_code: &str,
        scopes: &[String],
        observed: &ExternalAccount,
        request: &ExternalCredentialRequest,
    ) -> Result<ExternalCredentialLease, ExternalAccountServiceError> {
        let lock = self.refresh_lock(&observed.account_code);
        let _guard = lock.lock().await;
        // The wait may have taken a whole OAuth round trip: read the clock
        // and the record again instead of trusting the earlier snapshot.
        let now = now_millis();
        let account = self
            .store
            .find_account(user_code, scopes, &observed.account_code)?
            .ok_or(ExternalAccountServiceError::AccountNotFound)?;
        check_usable(&account)?;
        // Another caller may have rotated the token while this one waited. A
        // forced request whose 401 predates that rotation reuses the fresh
        // token too, so N concurrent rejections cost one refresh, not N.
        let rotated_while_waiting = account.credentials_encrypted != observed.credentials_encrypted;
        if account.access_token_usable(now) && (!request.force_refresh || rotated_while_waiting) {
            let credentials = self.decrypt_account(&account)?;
            return Ok(lease(&account, &credentials));
        }
        let credentials = self.decrypt_account(&account)?;
        let Some(refresh_token) = credentials
            .refresh_token
            .as_deref()
            .filter(|token| !token.trim().is_empty())
        else {
            let reason = "the account has no refresh token; authorize again";
            self.store.mark_account_status(
                &account.account_code,
                ExternalAccountStatus::AuthRequired,
                Some(reason),
                now,
            )?;
            return Err(reauthorization(&account, reason));
        };
        let (provider, engine) = self
            .registry
            .provider_with_engine(&account.provider_id)
            .await?;
        let resolved_spec = self.resolve_provider_spec(&provider)?;
        let expected = account.credentials_encrypted.clone();
        match engine
            .refresh_token(&OAuth2RefreshRequest {
                provider: resolved_spec,
                refresh_token: SecretValue::new(refresh_token.to_owned()),
                scopes: None,
                resource: request
                    .resource
                    .clone()
                    .or_else(|| provider.resource.clone()),
            })
            .await
        {
            Ok(grant) => {
                let mut granted_scopes = account.granted_scopes.clone();
                for scope in &grant.granted_scopes {
                    if !granted_scopes.contains(scope) {
                        granted_scopes.push(scope.clone());
                    }
                }
                let expires_at = token_expiry(&grant, now);
                let encrypted = self.encrypt(
                    &credential_payload(&grant, expires_at, Some(refresh_token)),
                    account.encryption_aad().as_bytes(),
                )?;
                let swapped = self.store.compare_and_swap_credentials(
                    &account.account_code,
                    expected.as_deref(),
                    &encrypted,
                    expires_at,
                    &granted_scopes,
                    now,
                )?;
                if !swapped {
                    tracing::info!(
                        account_code = %account.account_code,
                        "external account credentials were replaced concurrently; reusing them"
                    );
                }
                let latest = self
                    .store
                    .find_account(user_code, scopes, &account.account_code)?
                    .ok_or(ExternalAccountServiceError::AccountNotFound)?;
                let credentials = self.decrypt_account(&latest)?;
                Ok(lease(&latest, &credentials))
            }
            Err(error) => {
                let reason = refresh_failure_reason(&error);
                match classify_refresh_failure(&error) {
                    RefreshFailure::Reauthorize => {
                        self.store.mark_account_status(
                            &account.account_code,
                            ExternalAccountStatus::AuthRequired,
                            Some(&reason),
                            now,
                        )?;
                        Err(reauthorization(&account, &reason))
                    }
                    RefreshFailure::Revoked => {
                        self.store.mark_account_status(
                            &account.account_code,
                            ExternalAccountStatus::Revoked,
                            Some(&reason),
                            now,
                        )?;
                        Err(reauthorization(&account, &reason))
                    }
                    // Outages, rate limits and transport errors leave the
                    // stored grant untouched for the next attempt.
                    RefreshFailure::Transient => Err(error.into()),
                }
            }
        }
    }

    /// Best-effort revocation at the provider; `None` when nothing could or
    /// needed to be revoked.
    async fn revoke(&self, account: &ExternalAccount) -> Option<ExternalAccountServiceError> {
        let snapshot = match self.registry.current().await {
            Ok(snapshot) => snapshot,
            Err(error) => return Some(error),
        };
        let Some(provider) = snapshot.provider(&account.provider_id) else {
            return None;
        };
        let Some(engine) = snapshot.engine_for(&provider.pack_id) else {
            return None;
        };
        let resolved_spec = match self.resolve_provider_spec(provider) {
            Ok(spec) => spec,
            Err(error) => return Some(error),
        };
        let credentials = match self.decrypt_account(account) {
            Ok(credentials) => credentials,
            Err(error) => return Some(error),
        };
        let token = credentials
            .refresh_token
            .filter(|token| !token.trim().is_empty())
            .unwrap_or(credentials.access_token);
        engine
            .revoke_token(&OAuth2RevokeRequest {
                provider: resolved_spec,
                token: SecretValue::new(token),
            })
            .await
            .err()
            .map(ExternalAccountServiceError::from)
    }

    async fn fail_callback(
        &self,
        session: &ExternalAccountAuthSession,
        message: &str,
        now: i64,
    ) -> OAuthCallbackOutcome {
        if let Err(error) = self.store.fail_session(&session.session_id, message, now) {
            tracing::warn!(error = %error, "failed to record the authorization failure");
        }
        OAuthCallbackOutcome::Failed(message.to_owned())
    }

    /// Scope set of an authorization: provider defaults, the FULL declared
    /// `scopes[]` catalogue (one consent covers the whole provider family),
    /// everything enabled consumer packs need, the scopes an incremental target
    /// already had and the caller's explicit request.
    async fn requested_scopes(
        &self,
        user_code: &str,
        workspace_code: &str,
        provider: &RegisteredProvider,
        requested: Vec<String>,
        target_account_code: Option<&str>,
    ) -> Result<Vec<String>, ExternalAccountServiceError> {
        let snapshot = self.registry.current().await?;
        let declared: BTreeSet<&str> = provider
            .spec
            .scopes
            .iter()
            .map(|scope| scope.id.as_str())
            .collect();
        let requested = normalize_requested_scopes(requested)?;
        for scope in &requested {
            if !declared.is_empty() && !declared.contains(scope.as_str()) {
                // Explicit incremental authorization (for example an MCP
                // server's `WWW-Authenticate insufficient_scope` step-up) may
                // request a legitimate provider scope that the manifest's
                // `scopes[]` catalogue did not pre-register. Only the caller's
                // explicit, syntax-valid, bounded request reaches this branch;
                // provider defaults and required scopes still come solely from
                // the declared manifest, and the declared catalogue is never
                // rewritten. An invalid scope is rejected by the provider.
                tracing::info!(
                    provider_id = %provider.spec.id,
                    scope = %scope,
                    "allowing explicit incremental scope not pre-registered by the manifest"
                );
            }
        }
        let mut scopes: BTreeSet<String> = provider.spec.default_scopes.iter().cloned().collect();
        // Merge the provider's complete declared scope catalogue so a single
        // authorization covers every product the provider exposes instead of
        // only the scopes some currently enabled consumer happens to require.
        scopes.extend(provider.spec.scopes.iter().map(|scope| scope.id.clone()));
        scopes.extend(snapshot.required_scopes(&provider.spec.account_kind));
        // Resolve the incremental target: an explicit account code, otherwise
        // the provider's existing default account. Merging its granted scopes
        // keeps a step-up authorization from dropping previously granted
        // permissions when the caller only submits the missing scopes.
        let explicit_target = target_account_code.filter(|code| !code.trim().is_empty());
        let target = match explicit_target {
            Some(code) => {
                let account = self.store.find_account(
                    user_code,
                    &lookup_scopes(workspace_code),
                    code,
                )?;
                if let Some(account) = &account
                    && (account.account_kind != provider.spec.account_kind
                        || account.provider_id != provider.spec.id)
                {
                    return Err(ExternalAccountServiceError::InvalidRequest(
                        "target account belongs to another provider".into(),
                    ));
                }
                account
            }
            None => self
                .store
                .list_accounts(user_code, &lookup_scopes(workspace_code))?
                .into_iter()
                .filter(|account| {
                    account.provider_id == provider.spec.id
                        && account.account_kind == provider.spec.account_kind
                })
                .min_by_key(|account| {
                    (
                        !account.is_default,
                        account.status != ExternalAccountStatus::Connected,
                    )
                }),
        };
        if let Some(account) = target {
            scopes.extend(account.granted_scopes.iter().cloned());
        }
        scopes.extend(requested);
        Ok(scopes.into_iter().collect())
    }

    fn account_draft(
        &self,
        session: &ExternalAccountAuthSession,
        grant: &ExternalAccountGrant,
    ) -> ExternalAccountDraft {
        // A provider that reports granted scopes is authoritative: a scope
        // the user unchecked at the consent page is not recorded as granted.
        // Only providers that report nothing fall back to what was requested.
        let granted = if grant.granted_scopes.is_empty() {
            session.requested_scopes.clone()
        } else {
            grant.granted_scopes.clone()
        };
        ExternalAccountDraft {
            identity: ExternalAccountIdentity {
                workspace_code: session.workspace_code.clone(),
                owner_user_code: session.owner_user_code.clone(),
                account_kind: session.account_kind.clone(),
                provider_id: session.provider_id.clone(),
                external_subject: grant.subject.clone(),
            },
            display_label: grant.display_label.clone(),
            granted_scopes: granted,
        }
    }

    /// Builds the encrypting closure the store runs inside its transaction,
    /// once the final account code is known.
    fn credential_encryptor(&self, grant: ExternalAccountGrant) -> CredentialsEncrypt {
        let cipher = self.cipher.clone();
        let now = now_millis();
        Box::new(move |account: &ExternalAccount| {
            let expires_at = token_expiry(&grant, now);
            // A re-authorization whose grant carries no refresh token keeps
            // the one already stored instead of erasing it.
            let payload = credential_payload(
                &grant,
                expires_at,
                stored_refresh_token(cipher.as_ref(), account).as_deref(),
            );
            let encrypted = cipher
                .encrypt(&payload, account.encryption_aad().as_bytes())
                .map_err(|_| ExternalAccountServiceError::EncryptionUnavailable)?;
            let encoded = format!(
                "{ENVELOPE_PREFIX}{}",
                serde_json::to_string(&encrypted)
                    .map_err(|_| ExternalAccountServiceError::Storage)?
            );
            Ok((encoded, expires_at))
        })
    }

    /// Injects host-managed OAuth2 client credentials in memory immediately
    /// before calling the OAuth2 engine. Dynamic MCP OAuth 2.1 providers
    /// already carry managed credentials and pass through unchanged.
    fn resolve_provider_spec(
        &self,
        provider: &RegisteredProvider,
    ) -> Result<OAuth2ProviderSpec, ExternalAccountServiceError> {
        let mut spec = provider.spec.clone();
        if !spec.client_id.trim().is_empty() {
            return Ok(spec);
        }
        if let Some(record) = self.store.find_provider_credentials(&spec.id)? {
            spec.client_id = record.client_id;
            if let Some(encoded) = record.client_secret_encrypted.as_deref() {
                let decrypted = Zeroizing::new(self.decrypt(
                    encoded,
                    provider_client_encryption_aad(&spec.id).as_bytes(),
                )?);
                if !decrypted.is_empty() {
                    spec.client_secret = Some(SecretValue::new(decrypted.as_str().to_owned()));
                }
            }
        } else if let Some((client_id, client_secret)) = read_env_provider_credentials(&spec.id) {
            spec.client_id = client_id;
            spec.client_secret = client_secret.map(|secret| SecretValue::new(secret.as_str().to_owned()));
        }
        let has_client_id = !spec.client_id.trim().is_empty();
        let has_secret = spec
            .client_secret
            .as_ref()
            .is_some_and(|secret| !secret.is_empty());
        if !has_client_id || (spec.client_secret_required && !has_secret) {
            return Err(ExternalAccountServiceError::ClientCredentialsRequired {
                provider_id: spec.id,
            });
        }
        Ok(spec)
    }

    fn encrypt(&self, plaintext: &str, aad: &[u8]) -> Result<String, ExternalAccountServiceError> {
        let encrypted = self
            .cipher
            .encrypt(plaintext, aad)
            .map_err(|_| ExternalAccountServiceError::EncryptionUnavailable)?;
        serde_json::to_string(&encrypted)
            .map(|json| format!("{ENVELOPE_PREFIX}{json}"))
            .map_err(|_| ExternalAccountServiceError::Storage)
    }

    fn decrypt(&self, encoded: &str, aad: &[u8]) -> Result<String, ExternalAccountServiceError> {
        decrypt_with(self.cipher.as_ref(), encoded, aad)
    }

    fn decrypt_account(
        &self,
        account: &ExternalAccount,
    ) -> Result<ExternalAccountCredentials, ExternalAccountServiceError> {
        let encoded = account
            .credentials_encrypted
            .as_deref()
            .ok_or(ExternalAccountServiceError::EncryptionUnavailable)?;
        let plain = self.decrypt(encoded, account.encryption_aad().as_bytes())?;
        serde_json::from_str(&plain).map_err(|_| ExternalAccountServiceError::EncryptionUnavailable)
    }

    fn next_id(&self) -> Result<String, ExternalAccountServiceError> {
        self.ids
            .next_id()
            .map(|id| id.as_decimal_string())
            .map_err(|_| ExternalAccountServiceError::Storage)
    }

    fn refresh_lock(&self, account_code: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.refresh_locks
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(account_code.to_owned())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }
}

enum RefreshFailure {
    Reauthorize,
    Revoked,
    Transient,
}

fn classify_refresh_failure(
    error: &eliteforge_agent_external_account::ExternalAccountError,
) -> RefreshFailure {
    use eliteforge_agent_external_account::ExternalAccountError;
    match error {
        ExternalAccountError::ReauthorizationRequired { .. } | ExternalAccountError::Forbidden => {
            RefreshFailure::Reauthorize
        }
        ExternalAccountError::Invalid(message) | ExternalAccountError::Provider(message) => {
            let message = message.to_ascii_lowercase();
            if message.contains("revok") {
                RefreshFailure::Revoked
            } else if message.contains("invalid_grant")
                || message.contains("invalid grant")
                || message.contains("expired")
            {
                RefreshFailure::Reauthorize
            } else {
                RefreshFailure::Transient
            }
        }
        ExternalAccountError::EngineNotInstalled
        | ExternalAccountError::NotConnected { .. }
        | ExternalAccountError::InsufficientScopes { .. }
        | ExternalAccountError::RateLimited => RefreshFailure::Transient,
    }
}

fn refresh_failure_reason(
    error: &eliteforge_agent_external_account::ExternalAccountError,
) -> String {
    match error {
        eliteforge_agent_external_account::ExternalAccountError::ReauthorizationRequired {
            reason,
            ..
        } => reason.clone(),
        other => other.to_string(),
    }
}

fn token_expiry(grant: &ExternalAccountGrant, now: i64) -> Option<i64> {
    grant
        .expires_in
        .filter(|seconds| *seconds > 0)
        .map(|seconds| now.saturating_add((seconds as i64).saturating_mul(1000)))
}

/// Credential JSON of a grant. A grant without a refresh token inherits
/// `fallback_refresh_token`, so a refresh or re-authorization never erases a
/// refresh token the provider did not rotate (RFC 6749 §6).
fn credential_payload(
    grant: &ExternalAccountGrant,
    expires_at: Option<i64>,
    fallback_refresh_token: Option<&str>,
) -> String {
    let payload = ExternalAccountCredentials {
        access_token: grant.access_token.expose().to_owned(),
        refresh_token: grant
            .refresh_token
            .as_ref()
            .filter(|token| !token.is_empty())
            .map(|token| token.expose().to_owned())
            .or_else(|| {
                fallback_refresh_token
                    .filter(|token| !token.trim().is_empty())
                    .map(str::to_owned)
            }),
        token_type: DEFAULT_TOKEN_TYPE.to_owned(),
        expires_at,
    };
    serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into())
}

fn decrypt_with(
    cipher: &dyn VariableCipher,
    encoded: &str,
    aad: &[u8],
) -> Result<String, ExternalAccountServiceError> {
    let payload = encoded
        .trim()
        .strip_prefix(ENVELOPE_PREFIX)
        .ok_or(ExternalAccountServiceError::EncryptionUnavailable)?;
    let encrypted: EncryptedVariableValue = serde_json::from_str(payload)
        .map_err(|_| ExternalAccountServiceError::EncryptionUnavailable)?;
    cipher
        .decrypt(&encrypted, aad)
        .map_err(|_| ExternalAccountServiceError::EncryptionUnavailable)
}

/// Refresh token of the credentials already stored for `account`. A record
/// without credentials yields `None`; unreadable credentials also yield
/// `None` so a fresh authorization is not blocked by an old blob, but the
/// failure is logged because the new grant then has no refresh token.
fn stored_refresh_token(cipher: &dyn VariableCipher, account: &ExternalAccount) -> Option<String> {
    let encoded = account.credentials_encrypted.as_deref()?;
    let plain = match decrypt_with(cipher, encoded, account.encryption_aad().as_bytes()) {
        Ok(plain) => plain,
        Err(error) => {
            tracing::warn!(
                %error,
                account_code = %account.account_code,
                "stored credentials are unreadable; the new grant keeps no refresh token"
            );
            return None;
        }
    };
    let credentials: ExternalAccountCredentials = match serde_json::from_str(&plain) {
        Ok(credentials) => credentials,
        Err(error) => {
            tracing::warn!(
                %error,
                account_code = %account.account_code,
                "stored credentials are malformed; the new grant keeps no refresh token"
            );
            return None;
        }
    };
    credentials
        .refresh_token
        .filter(|token| !token.trim().is_empty())
}

fn lease(
    account: &ExternalAccount,
    credentials: &ExternalAccountCredentials,
) -> ExternalCredentialLease {
    ExternalCredentialLease {
        account_code: account.account_code.clone(),
        token_type: if credentials.token_type.trim().is_empty() {
            DEFAULT_TOKEN_TYPE.to_owned()
        } else {
            credentials.token_type.clone()
        },
        bearer_token: SecretValue::new(credentials.access_token.clone()),
        expires_at: account
            .access_expires_at
            .or(credentials.expires_at)
            .unwrap_or(0)
            .max(0) as u64,
    }
}

fn check_usable(account: &ExternalAccount) -> Result<(), ExternalAccountServiceError> {
    match account.status {
        ExternalAccountStatus::Connected => Ok(()),
        ExternalAccountStatus::Revoked => Err(reauthorization(
            account,
            "the grant was revoked at the provider; authorize again",
        )),
        ExternalAccountStatus::AuthRequired => Err(reauthorization(
            account,
            account
                .last_error
                .as_deref()
                .unwrap_or("authorization is required again"),
        )),
    }
}

fn reauthorization(account: &ExternalAccount, reason: &str) -> ExternalAccountServiceError {
    ExternalAccountServiceError::ReauthorizationRequired {
        account_code: account.account_code.clone(),
        reason: reason.to_owned(),
    }
}

/// Cap on explicitly requested incremental scopes (step-up challenges).
pub(crate) const MAX_REQUESTED_SCOPES: usize = 64;
/// Longest accepted single OAuth scope token.
pub(crate) const MAX_SCOPE_TOKEN_BYTES: usize = 1024;

/// RFC 6749 §3.3 `scope-token`: printable ASCII except space, `"` and `\`.
/// Explicit incremental scopes must remain syntactically valid before they are
/// added to an authorization URL; invalid input is rejected rather than sent.
pub(crate) fn is_valid_oauth_scope_token(scope: &str) -> bool {
    !scope.is_empty()
        && scope.len() <= MAX_SCOPE_TOKEN_BYTES
        && scope.bytes().all(|byte| {
            byte == 0x21 || (0x23..=0x5B).contains(&byte) || (0x5D..=0x7E).contains(&byte)
        })
}

/// Trim, validate and de-duplicate explicitly requested authorization scopes.
///
/// Shared by the external-account authorization flow and MCP OAuth step-up so
/// invalid/oversized scope lists are rejected before any discovery, DCR or
/// persisted provider state is touched. Validation is the single source of
/// truth for RFC 6749 token syntax and the count/length bounds.
pub(crate) fn normalize_requested_scopes(
    requested: Vec<String>,
) -> Result<Vec<String>, ExternalAccountServiceError> {
    if requested.len() > MAX_REQUESTED_SCOPES {
        return Err(ExternalAccountServiceError::InvalidRequest(format!(
            "too many requested scopes (at most {MAX_REQUESTED_SCOPES})"
        )));
    }
    let mut normalized: Vec<String> = Vec::with_capacity(requested.len());
    for raw in requested {
        let scope = raw.trim();
        if scope.is_empty() {
            return Err(ExternalAccountServiceError::InvalidRequest(
                "requested scopes must not be empty".into(),
            ));
        }
        if !is_valid_oauth_scope_token(scope) {
            return Err(ExternalAccountServiceError::InvalidRequest(format!(
                "requested scope `{scope}` is not a valid OAuth scope token"
            )));
        }
        if !normalized.iter().any(|existing| existing == scope) {
            normalized.push(scope.to_owned());
        }
    }
    Ok(normalized)
}

/// Lookup scopes of a run or request: the given workspace first, then the
/// platform scope where the settings page connects accounts.
fn lookup_scopes(workspace_code: &str) -> Vec<String> {
    let workspace_code = normalize_workspace(workspace_code);
    let mut scopes = vec![workspace_code];
    if scopes[0] != PLATFORM_WORKSPACE_CODE {
        scopes.push(PLATFORM_WORKSPACE_CODE.to_owned());
    }
    scopes
}

fn normalize_workspace(workspace_code: &str) -> String {
    match workspace_code.trim() {
        "" => PLATFORM_WORKSPACE_CODE.to_owned(),
        value => value.to_owned(),
    }
}

fn require_owner(user_code: &str) -> Result<(), ExternalAccountServiceError> {
    if user_code.trim().is_empty() {
        Err(ExternalAccountServiceError::Forbidden)
    } else {
        Ok(())
    }
}

fn provider_display_name(
    catalog: Option<&ExternalAccountCatalogSnapshot>,
    provider_id: &str,
) -> String {
    catalog
        .and_then(|catalog| catalog.provider(provider_id))
        .map(|provider| provider.spec.display_name.clone())
        .unwrap_or_else(|| provider_id.to_owned())
}

fn required_pack_views(
    catalog: Option<&ExternalAccountCatalogSnapshot>,
    account_kind: &str,
) -> Vec<ExternalAccountRequiredPackView> {
    catalog
        .map(|catalog| catalog.requirements_for(account_kind))
        .unwrap_or_default()
        .into_iter()
        .map(|entry| ExternalAccountRequiredPackView {
            pack_id: entry.pack_id.clone(),
            pack_name: entry.pack_name.clone(),
            scopes: entry.requirement.scopes.clone(),
            required: entry.requirement.required,
        })
        .collect()
}

fn provider_env_suffix(provider_id: &str) -> String {
    provider_id
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() {
                ch.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn read_env_provider_credentials(
    provider_id: &str,
) -> Option<(String, Option<Zeroizing<String>>)> {
    let suffix = provider_env_suffix(provider_id);
    let client_id = std::env::var(format!("TRON_OAUTH_CLIENT_ID_{suffix}"))
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())?;
    let client_secret = std::env::var(format!("TRON_OAUTH_CLIENT_SECRET_{suffix}"))
        .ok()
        .map(Zeroizing::new)
        .filter(|value| !value.trim().is_empty())
        .map(|value| Zeroizing::new(value.trim().to_owned()));
    Some((client_id, client_secret))
}

fn provider_view(
    catalog: &ExternalAccountCatalogSnapshot,
    provider: &ExternalAccountCatalogProvider,
    stored: Option<&ExternalAccountProviderCredentialsRecord>,
    redirect_uri: &str,
) -> ExternalAccountProviderView {
    let (configured, client_id, has_secret, source) = if !provider.spec.client_id.trim().is_empty()
    {
        (
            true,
            None,
            provider.has_managed_client_secret,
            ExternalAccountCredentialSource::Managed,
        )
    } else if let Some(record) = stored {
        let has_id = !record.client_id.trim().is_empty();
        let has_secret = record
            .client_secret_encrypted
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty());
        (
            has_id && (!provider.spec.client_secret_required || has_secret),
            has_id.then(|| record.client_id.clone()),
            has_secret,
            ExternalAccountCredentialSource::HostVault,
        )
    } else if let Some((env_client_id, env_secret)) = read_env_provider_credentials(&provider.spec.id)
    {
        let has_secret = env_secret.is_some();
        (
            !provider.spec.client_secret_required || has_secret,
            Some(env_client_id),
            has_secret,
            ExternalAccountCredentialSource::Environment,
        )
    } else {
        (
            false,
            None,
            false,
            ExternalAccountCredentialSource::Unconfigured,
        )
    };
    ExternalAccountProviderView {
        provider_id: provider.spec.id.clone(),
        account_kind: provider.spec.account_kind.clone(),
        display_name: provider.spec.display_name.clone(),
        pack_id: provider.pack_id.clone(),
        pack_name: provider.pack_name.clone(),
        engine_ready: catalog.is_engine_ready(&provider.pack_id),
        orphan: false,
        scopes: provider.spec.scopes.clone(),
        required_by_packs: required_pack_views(Some(catalog), &provider.spec.account_kind),
        client_credentials_configured: configured,
        client_id,
        has_client_secret: has_secret,
        client_secret_required: provider.spec.client_secret_required,
        client_credentials_source: source,
        redirect_uri: redirect_uri.to_owned(),
    }
}

fn orphan_provider_view(
    provider_id: String,
    account_kind: String,
    redirect_uri: &str,
) -> ExternalAccountProviderView {
    ExternalAccountProviderView {
        pack_id: provider_id.clone(),
        pack_name: provider_id.clone(),
        provider_id,
        display_name: account_kind.clone(),
        account_kind,
        engine_ready: false,
        orphan: true,
        scopes: Vec::new(),
        required_by_packs: Vec::new(),
        client_credentials_configured: false,
        client_id: None,
        has_client_secret: false,
        client_secret_required: false,
        client_credentials_source: ExternalAccountCredentialSource::Unconfigured,
        redirect_uri: redirect_uri.to_owned(),
    }
}

fn account_view(
    catalog: Option<&ExternalAccountCatalogSnapshot>,
    account: &ExternalAccount,
) -> ExternalAccountView {
    ExternalAccountView {
        account_code: account.account_code.clone(),
        account_kind: account.account_kind.clone(),
        provider_id: account.provider_id.clone(),
        display_name: provider_display_name(catalog, &account.provider_id),
        display_label: account.display_label.clone(),
        is_default: account.is_default,
        status: account.status,
        granted_scopes: account.granted_scopes.clone(),
        last_error: account.last_error.clone(),
        created_at: account.created_at,
        updated_at: account.updated_at,
        used_by_packs: catalog
            .map(|catalog| catalog.requirements_for(&account.account_kind))
            .unwrap_or_default()
            .into_iter()
            .map(|entry| ExternalAccountUsedByPackView {
                pack_id: entry.pack_id.clone(),
                pack_name: entry.pack_name.clone(),
            })
            .collect(),
    }
}
