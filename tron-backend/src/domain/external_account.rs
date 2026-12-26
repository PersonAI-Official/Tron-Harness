//! Connected third-party accounts and their OAuth2 authorization sessions.
//!
//! Credentials are opaque ciphertext at this layer. Decryption, scope checks
//! and OAuth2 protocol steps belong to the application service; this module
//! defines the records, their states and the persistence port.

use serde::{Deserialize, Serialize};

/// Prefix of persisted account codes: `EXTACCT-<snowflake>`.
pub const EXTERNAL_ACCOUNT_CODE_PREFIX: &str = "EXTACCT";
/// Prefix of persisted authorization session codes: `EXTAUTH-<snowflake>`.
pub const EXTERNAL_ACCOUNT_SESSION_CODE_PREFIX: &str = "EXTAUTH";
/// Workspace scope of platform-wide accounts. The settings page connects
/// accounts here and every Agent run may fall back to them.
pub const PLATFORM_WORKSPACE_CODE: &str = "PLATFORM";
/// An authorization session can be consumed for ten minutes after it starts.
pub const AUTHORIZATION_SESSION_TTL_MILLIS: i64 = 10 * 60 * 1000;
/// Access tokens are refreshed this long before they expire.
pub const TOKEN_REFRESH_LEAD_MILLIS: i64 = 120_000;

/// Connection state of a stored account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExternalAccountStatus {
    Connected,
    /// The provider rejected the grant; the user must authorize again.
    AuthRequired,
    /// The grant was revoked at the provider and cannot be refreshed.
    Revoked,
}

impl ExternalAccountStatus {
    pub const fn storage_value(self) -> &'static str {
        match self {
            Self::Connected => "CONNECTED",
            Self::AuthRequired => "AUTH_REQUIRED",
            Self::Revoked => "REVOKED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "CONNECTED" => Some(Self::Connected),
            "AUTH_REQUIRED" => Some(Self::AuthRequired),
            "REVOKED" => Some(Self::Revoked),
            _ => None,
        }
    }
}

/// Lifecycle of one browser authorization. `Consuming` is the internal state
/// between the atomic state consumption and the code exchange; readers report
/// it as still pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ExternalAccountSessionStatus {
    Pending,
    Consuming,
    Completed,
    Failed,
    Expired,
}

impl ExternalAccountSessionStatus {
    pub const fn storage_value(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Consuming => "CONSUMING",
            Self::Completed => "COMPLETED",
            Self::Failed => "FAILED",
            Self::Expired => "EXPIRED",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "PENDING" => Some(Self::Pending),
            "CONSUMING" => Some(Self::Consuming),
            "COMPLETED" => Some(Self::Completed),
            "FAILED" => Some(Self::Failed),
            "EXPIRED" => Some(Self::Expired),
            _ => None,
        }
    }
}

/// A connected account. `credentials_encrypted` is opaque ciphertext that only
/// the application service decrypts; it never appears in a view.
#[derive(Debug, Clone)]
pub struct ExternalAccount {
    pub account_code: String,
    pub workspace_code: String,
    pub owner_user_code: String,
    pub account_kind: String,
    pub provider_id: String,
    pub external_subject: String,
    pub display_label: String,
    pub is_default: bool,
    pub status: ExternalAccountStatus,
    pub granted_scopes: Vec<String>,
    pub credentials_encrypted: Option<String>,
    /// Unix epoch milliseconds; `None` when the access token does not expire.
    pub access_expires_at: Option<i64>,
    pub last_error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ExternalAccount {
    /// Identity used to bind the ciphertext to this exact record.
    pub fn encryption_aad(&self) -> String {
        account_encryption_aad(
            &self.workspace_code,
            &self.owner_user_code,
            &self.account_code,
        )
    }

    /// Whether the access token is usable without a refresh round trip.
    pub fn access_token_usable(&self, now: i64) -> bool {
        self.status == ExternalAccountStatus::Connected
            && self
                .access_expires_at
                .is_none_or(|expires_at| expires_at > now.saturating_add(TOKEN_REFRESH_LEAD_MILLIS))
    }
}

/// Uniqueness key of an account: one provider identity per owner, workspace
/// and account kind.
#[derive(Debug, Clone)]
pub struct ExternalAccountIdentity {
    pub workspace_code: String,
    pub owner_user_code: String,
    pub account_kind: String,
    pub provider_id: String,
    pub external_subject: String,
}

/// Account fields written when an authorization completes.
#[derive(Debug, Clone)]
pub struct ExternalAccountDraft {
    pub identity: ExternalAccountIdentity,
    pub display_label: String,
    pub granted_scopes: Vec<String>,
}

/// Binds account ciphertext to its owner scope and record code.
pub fn account_encryption_aad(
    workspace_code: &str,
    owner_user_code: &str,
    account_code: &str,
) -> String {
    format!("ext-acct:{workspace_code}:{owner_user_code}:{account_code}")
}

/// Binds the ephemeral PKCE verifier of an authorization session.
pub fn session_encryption_aad(session_id: &str) -> String {
    format!("ext-acct-session:{session_id}")
}

/// Binds host-managed OAuth2 client secrets to their provider ID.
pub fn provider_client_encryption_aad(provider_id: &str) -> String {
    format!("ext-acct-provider-client:{provider_id}")
}

/// Persisted host-managed OAuth2 client credentials for one pack-declared provider.
#[derive(Debug, Clone)]
pub struct ExternalAccountProviderCredentialsRecord {
    pub provider_id: String,
    pub client_id: String,
    pub client_secret_encrypted: Option<String>,
    pub updated_at: i64,
}

/// One browser authorization round trip. Only the SHA-256 of the OAuth2
/// `state` is stored; the clear value travels with the browser.
#[derive(Debug, Clone)]
pub struct ExternalAccountAuthSession {
    pub session_id: String,
    pub state_hash: String,
    pub workspace_code: String,
    pub owner_user_code: String,
    pub account_kind: String,
    pub provider_id: String,
    /// Account whose granted scopes an incremental authorization extends.
    pub target_account_code: Option<String>,
    pub redirect_uri: String,
    pub requested_scopes: Vec<String>,
    /// Ciphertext of the PKCE verifier; cleared once the session completes.
    pub ephemeral_encrypted: Option<String>,
    pub status: ExternalAccountSessionStatus,
    pub result_account_code: Option<String>,
    pub error_message: Option<String>,
    pub expires_at: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ExternalAccountAuthSession {
    /// State reported to polling clients. An unfinished session past its
    /// deadline reads as expired without a write.
    pub fn reported_status(&self, now: i64) -> ExternalAccountSessionStatus {
        match self.status {
            ExternalAccountSessionStatus::Consuming => ExternalAccountSessionStatus::Pending,
            ExternalAccountSessionStatus::Pending if now >= self.expires_at => {
                ExternalAccountSessionStatus::Expired
            }
            status => status,
        }
    }
}

/// Decrypted token material of an account. It is never part of a view and
/// the refresh token never leaves the service.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExternalAccountCredentials {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub token_type: String,
    pub expires_at: Option<i64>,
}

/// Tokens never reach a log or an error report: both fields print as
/// `[REDACTED]` regardless of whether a value is present.
impl std::fmt::Debug for ExternalAccountCredentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ExternalAccountCredentials")
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("token_type", &self.token_type)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Failures of the external account service. The HTTP adapter maps them to
/// status codes and translated messages; the broker converts them to the
/// Framework error contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalAccountServiceError {
    /// No enabled pack declares the provider.
    ProviderNotFound,
    /// No pack contributes an OAuth2 engine implementation.
    EngineNotInstalled,
    /// Host-managed OAuth2 client credentials are missing for a pack-declared provider.
    ClientCredentialsRequired {
        provider_id: String,
    },
    /// The Framework runtime could not be assembled to inspect engines.
    EngineUnavailable(String),
    /// The caller owns no identity or does not own the record.
    Forbidden,
    AccountNotFound,
    SessionNotFound,
    SessionExpired,
    /// The one-time state was already consumed or never existed.
    SessionRejected,
    NotConnected {
        account_kind: String,
    },
    InsufficientScopes {
        account_kind: String,
        missing_scopes: Vec<String>,
    },
    ReauthorizationRequired {
        account_code: String,
        reason: String,
    },
    /// The provider refused to revoke the grant; the account is kept unless
    /// the caller forces the disconnect. `source` is the underlying failure.
    RevokeFailed {
        account_code: String,
        source: Box<ExternalAccountServiceError>,
    },
    InvalidRequest(String),
    Provider(String),
    RateLimited,
    EncryptionUnavailable,
    Storage,
}

impl ExternalAccountServiceError {
    /// Stable log tag.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::ProviderNotFound => "providerNotFound",
            Self::EngineNotInstalled => "engineNotInstalled",
            Self::ClientCredentialsRequired { .. } => "clientCredentialsRequired",
            Self::EngineUnavailable(_) => "engineUnavailable",
            Self::Forbidden => "forbidden",
            Self::AccountNotFound => "accountNotFound",
            Self::SessionNotFound => "sessionNotFound",
            Self::SessionExpired => "sessionExpired",
            Self::SessionRejected => "sessionRejected",
            Self::NotConnected { .. } => "notConnected",
            Self::InsufficientScopes { .. } => "insufficientScopes",
            Self::ReauthorizationRequired { .. } => "reauthorizationRequired",
            Self::RevokeFailed { .. } => "revokeFailed",
            Self::InvalidRequest(_) => "invalidRequest",
            Self::Provider(_) => "provider",
            Self::RateLimited => "rateLimited",
            Self::EncryptionUnavailable => "encryptionUnavailable",
            Self::Storage => "storage",
        }
    }
}

impl std::fmt::Display for ExternalAccountServiceError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProviderNotFound => {
                formatter.write_str("the provider is not declared by any enabled pack")
            }
            Self::EngineNotInstalled => formatter.write_str("no OAuth2 engine is installed"),
            Self::ClientCredentialsRequired { provider_id } => {
                write!(
                    formatter,
                    "OAuth2 client credentials are not configured for provider `{provider_id}`"
                )
            }
            Self::EngineUnavailable(detail) => {
                formatter.write_str("the capability runtime is unavailable: ")?;
                formatter.write_str(detail)
            }
            Self::Forbidden => {
                formatter.write_str("the caller does not own this external account resource")
            }
            Self::AccountNotFound => formatter.write_str("the external account was not found"),
            Self::SessionNotFound => formatter.write_str("the authorization session was not found"),
            Self::SessionExpired => formatter.write_str("the authorization session expired"),
            Self::SessionRejected => {
                formatter.write_str("the authorization state is invalid or was already used")
            }
            Self::NotConnected { account_kind } => {
                formatter.write_str("no ")?;
                formatter.write_str(account_kind)?;
                formatter.write_str(" account is connected")
            }
            Self::InsufficientScopes {
                account_kind,
                missing_scopes,
            } => {
                formatter.write_str("the ")?;
                formatter.write_str(account_kind)?;
                formatter.write_str(" account lacks scopes: ")?;
                formatter.write_str(&missing_scopes.join(", "))
            }
            Self::ReauthorizationRequired {
                account_code,
                reason,
            } => write!(
                formatter,
                "account {account_code} must be reauthorized: {reason}"
            ),
            Self::RevokeFailed {
                account_code,
                source,
            } => write!(
                formatter,
                "revoking account {account_code} at the provider failed: {source}"
            ),
            Self::InvalidRequest(message) | Self::Provider(message) => formatter.write_str(message),
            Self::RateLimited => formatter.write_str("the provider rate limit was exceeded"),
            Self::EncryptionUnavailable => {
                formatter.write_str("credential encryption is unavailable")
            }
            Self::Storage => formatter.write_str("external account storage failed"),
        }
    }
}

impl std::error::Error for ExternalAccountServiceError {}

impl From<eliteforge_agent_external_account::ExternalAccountError> for ExternalAccountServiceError {
    fn from(error: eliteforge_agent_external_account::ExternalAccountError) -> Self {
        use eliteforge_agent_external_account::ExternalAccountError as Engine;
        match error {
            Engine::EngineNotInstalled => Self::EngineNotInstalled,
            Engine::NotConnected { account_kind } => Self::NotConnected { account_kind },
            Engine::InsufficientScopes {
                account_kind,
                missing_scopes,
            } => Self::InsufficientScopes {
                account_kind,
                missing_scopes,
            },
            Engine::ReauthorizationRequired {
                account_code,
                reason,
            } => Self::ReauthorizationRequired {
                account_code,
                reason,
            },
            Engine::Forbidden => Self::Forbidden,
            Engine::Provider(message) => Self::Provider(message),
            Engine::RateLimited => Self::RateLimited,
            Engine::Invalid(message) => Self::InvalidRequest(message),
        }
    }
}

/// Encrypts credentials for the account resolved inside the store transaction.
/// The callback receives the existing record on an incremental authorization
/// or a fresh record with a newly generated code.
pub type CredentialsEncrypt = Box<
    dyn FnOnce(&ExternalAccount) -> Result<(String, Option<i64>), ExternalAccountServiceError>
        + Send
        + 'static,
>;

/// Persistence port of the external account service. Every method is atomic
/// with respect to the records it touches.
pub trait ExternalAccountStore: Send + Sync {
    /// Accounts of one owner inside any of `workspaces`, newest first.
    /// `workspaces` lists the owner scopes with lookup priority.
    fn list_accounts(
        &self,
        owner_user_code: &str,
        workspaces: &[String],
    ) -> Result<Vec<ExternalAccount>, ExternalAccountServiceError>;
    /// One owned account by code; `workspaces` bound the owner scope.
    fn find_account(
        &self,
        owner_user_code: &str,
        workspaces: &[String],
        account_code: &str,
    ) -> Result<Option<ExternalAccount>, ExternalAccountServiceError>;
    /// Default account of a kind, preferring the first workspace listed.
    fn find_account_of_kind(
        &self,
        owner_user_code: &str,
        workspaces: &[String],
        account_kind: &str,
    ) -> Result<Option<ExternalAccount>, ExternalAccountServiceError>;
    /// Whether the owner already holds an account of this kind.
    fn count_accounts_of_kind(
        &self,
        owner_user_code: &str,
        workspace_code: &str,
        account_kind: &str,
        account_code: &str,
    ) -> Result<i64, ExternalAccountServiceError>;
    fn insert_session(
        &self,
        session: &ExternalAccountAuthSession,
    ) -> Result<(), ExternalAccountServiceError>;
    /// Atomically moves a pending, unexpired session with this state hash to
    /// `Consuming`. Unknown, consumed and expired states are rejected.
    fn consume_session(
        &self,
        state_hash: &str,
        now: i64,
    ) -> Result<ExternalAccountAuthSession, ExternalAccountServiceError>;
    fn find_session(
        &self,
        session_id: &str,
    ) -> Result<Option<ExternalAccountAuthSession>, ExternalAccountServiceError>;
    /// Marks a consumed session as failed and clears its ephemeral secret.
    fn fail_session(
        &self,
        session_id: &str,
        message: &str,
        now: i64,
    ) -> Result<(), ExternalAccountServiceError>;
    /// Upserts the account of a consumed session, makes the first account of
    /// its kind the default and completes the session in one transaction.
    fn complete_session(
        &self,
        session: &ExternalAccountAuthSession,
        draft: &ExternalAccountDraft,
        new_account_code: &str,
        encrypt: CredentialsEncrypt,
        now: i64,
    ) -> Result<ExternalAccount, ExternalAccountServiceError>;
    /// Deletes finished sessions last updated before `before`. Returns the
    /// number of removed rows.
    fn prune_sessions(&self, before: i64) -> Result<usize, ExternalAccountServiceError>;
    /// Clears the default flag of sibling accounts and sets it on this one.
    fn set_default(
        &self,
        owner_user_code: &str,
        workspace_code: &str,
        account_code: &str,
        now: i64,
    ) -> Result<ExternalAccount, ExternalAccountServiceError>;
    fn delete_account(
        &self,
        owner_user_code: &str,
        workspace_code: &str,
        account_code: &str,
    ) -> Result<ExternalAccount, ExternalAccountServiceError>;
    /// Writes refreshed credentials only while the stored ciphertext is still
    /// `expected`. Returns whether the write happened.
    fn compare_and_swap_credentials(
        &self,
        account_code: &str,
        expected_encrypted: Option<&str>,
        credentials_encrypted: &str,
        access_expires_at: Option<i64>,
        granted_scopes: &[String],
        now: i64,
    ) -> Result<bool, ExternalAccountServiceError>;
    /// Records a connection state without touching credentials.
    fn mark_account_status(
        &self,
        account_code: &str,
        status: ExternalAccountStatus,
        last_error: Option<&str>,
        now: i64,
    ) -> Result<(), ExternalAccountServiceError>;
    /// Lists all host-managed OAuth2 provider client credentials.
    fn list_provider_credentials(
        &self,
    ) -> Result<Vec<ExternalAccountProviderCredentialsRecord>, ExternalAccountServiceError>;
    /// Finds host-managed OAuth2 client credentials for one provider.
    fn find_provider_credentials(
        &self,
        provider_id: &str,
    ) -> Result<Option<ExternalAccountProviderCredentialsRecord>, ExternalAccountServiceError>;
    /// Inserts or updates host-managed OAuth2 client credentials for one provider.
    fn upsert_provider_credentials(
        &self,
        record: &ExternalAccountProviderCredentialsRecord,
    ) -> Result<(), ExternalAccountServiceError>;
    /// Deletes host-managed OAuth2 client credentials for one provider.
    fn delete_provider_credentials(
        &self,
        provider_id: &str,
    ) -> Result<bool, ExternalAccountServiceError>;
}
