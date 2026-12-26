//! External account HTTP adapter: provider catalog, connected accounts,
//! browser authorization sessions and the public OAuth2 callback page.
//!
//! Every endpoint has its own DTO. The callback is mounted outside the
//! profile-protected routes; it trusts nothing but the one-time `state`
//! that the service consumes atomically.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::Html,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};
use tron_i18n::t;

use crate::{
    adapters::inbound::http::auth::RequestAuthContext,
    app::AppState,
    application::external_account::{
        ExternalAccountAuthorizationSessionView, ExternalAccountAuthorizationStateView,
        ExternalAccountCredentialSource, ExternalAccountDisconnectView,
        ExternalAccountProviderView, ExternalAccountView, OAuthCallbackOutcome,
    },
    domain::external_account::{
        ExternalAccountServiceError, ExternalAccountSessionStatus, ExternalAccountStatus,
        PLATFORM_WORKSPACE_CODE,
    },
    response::ApiResponse,
    shared::locale::SupportedLocale,
};
use eliteforge_agent_external_account::ExternalScopeDescriptor;

/// Profile-protected management routes.
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/external-accounts/providers", get(providers))
        .route(
            "/api/v1/external-accounts/providers/{provider_id}/credentials",
            axum::routing::put(save_provider_credentials).delete(clear_provider_credentials),
        )
        .route("/api/v1/external-accounts", get(list_accounts))
        .route(
            "/api/v1/external-accounts/authorizations",
            post(start_authorization),
        )
        .route(
            "/api/v1/external-accounts/authorizations/{session_id}",
            get(authorization_state),
        )
        .route(
            "/api/v1/external-accounts/{account_code}/default",
            patch(set_default),
        )
        .route(
            "/api/v1/external-accounts/{account_code}",
            axum::routing::delete(disconnect),
        )
}

/// Public callback the provider redirects the browser to. It is mounted next
/// to the other public routes and relies on the one-time state only.
pub fn callback_routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/external-accounts/oauth/callback",
        get(oauth_callback),
    )
}

// Query strings stay lenient: providers append their own parameters and the
// management routes share one query namespace.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct WorkspaceQuery {
    #[serde(default)]
    workspace_code: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct DisconnectQuery {
    #[serde(default)]
    force: Option<bool>,
}

#[derive(Deserialize, Default)]
struct CallbackQuery {
    #[serde(default)]
    state: Option<String>,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    error: Option<String>,
    // RFC 6749 §4.2.2.1 names it `error_description`; camelCase renaming
    // would silently drop the provider's reason.
    #[serde(default)]
    error_description: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartAuthorizationRequest {
    provider_id: String,
    #[serde(default)]
    requested_scopes: Vec<String>,
    #[serde(default)]
    target_account_code: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProvidersResponse {
    providers: Vec<ProviderResponse>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SaveProviderCredentialsRequest {
    client_id: String,
    #[serde(default)]
    client_secret: Option<String>,
}

impl std::fmt::Debug for SaveProviderCredentialsRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SaveProviderCredentialsRequest")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProviderResponse {
    provider_id: String,
    account_kind: String,
    display_name: String,
    pack_id: String,
    pack_name: String,
    engine_ready: bool,
    orphan: bool,
    scopes: Vec<ExternalScopeDescriptor>,
    required_by_packs: Vec<RequiredPackResponse>,
    client_credentials_configured: bool,
    client_id: Option<String>,
    has_client_secret: bool,
    client_secret_required: bool,
    client_credentials_source: ExternalAccountCredentialSource,
    redirect_uri: String,
}

impl From<ExternalAccountProviderView> for ProviderResponse {
    fn from(value: ExternalAccountProviderView) -> Self {
        Self {
            provider_id: value.provider_id,
            account_kind: value.account_kind,
            display_name: value.display_name,
            pack_id: value.pack_id,
            pack_name: value.pack_name,
            engine_ready: value.engine_ready,
            orphan: value.orphan,
            scopes: value.scopes,
            required_by_packs: value
                .required_by_packs
                .into_iter()
                .map(|pack| RequiredPackResponse {
                    pack_id: pack.pack_id,
                    pack_name: pack.pack_name,
                    scopes: pack.scopes,
                    required: pack.required,
                })
                .collect(),
            client_credentials_configured: value.client_credentials_configured,
            client_id: value.client_id,
            has_client_secret: value.has_client_secret,
            client_secret_required: value.client_secret_required,
            client_credentials_source: value.client_credentials_source,
            redirect_uri: value.redirect_uri,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RequiredPackResponse {
    pack_id: String,
    pack_name: String,
    scopes: Vec<String>,
    required: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountsResponse {
    accounts: Vec<AccountResponse>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountResponse {
    account_code: String,
    account_kind: String,
    provider_id: String,
    display_name: String,
    display_label: String,
    is_default: bool,
    status: ExternalAccountStatus,
    granted_scopes: Vec<String>,
    last_error: Option<String>,
    created_at: i64,
    updated_at: i64,
    used_by_packs: Vec<UsedByPackResponse>,
}

impl From<ExternalAccountView> for AccountResponse {
    fn from(value: ExternalAccountView) -> Self {
        Self {
            account_code: value.account_code,
            account_kind: value.account_kind,
            provider_id: value.provider_id,
            display_name: value.display_name,
            display_label: value.display_label,
            is_default: value.is_default,
            status: value.status,
            granted_scopes: value.granted_scopes,
            last_error: value.last_error,
            created_at: value.created_at,
            updated_at: value.updated_at,
            used_by_packs: value
                .used_by_packs
                .into_iter()
                .map(|pack| UsedByPackResponse {
                    pack_id: pack.pack_id,
                    pack_name: pack.pack_name,
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UsedByPackResponse {
    pack_id: String,
    pack_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthorizationSessionResponse {
    session_id: String,
    authorize_url: String,
    expires_at: i64,
}

impl From<ExternalAccountAuthorizationSessionView> for AuthorizationSessionResponse {
    fn from(value: ExternalAccountAuthorizationSessionView) -> Self {
        Self {
            session_id: value.session_id,
            authorize_url: value.authorize_url,
            expires_at: value.expires_at,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthorizationStateResponse {
    session_id: String,
    status: ExternalAccountSessionStatus,
    account: Option<AccountResponse>,
    error_message: Option<String>,
}

impl From<ExternalAccountAuthorizationStateView> for AuthorizationStateResponse {
    fn from(value: ExternalAccountAuthorizationStateView) -> Self {
        Self {
            session_id: value.session_id,
            status: value.status,
            account: value.account.map(AccountResponse::from),
            error_message: value.error_message,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DisconnectResponse {
    account_code: String,
    disconnected: bool,
}

impl From<ExternalAccountDisconnectView> for DisconnectResponse {
    fn from(value: ExternalAccountDisconnectView) -> Self {
        Self {
            account_code: value.account_code,
            disconnected: value.disconnected,
        }
    }
}

/// `data` of `EXTERNAL_ACCOUNT_REVOKE_FAILED`: the account is kept and the
/// client may repeat the DELETE with `force=true`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RevokeFailedResponse {
    account_code: String,
    force_available: bool,
    /// Why the provider refused the revocation.
    reason: String,
}

fn scope(query: &WorkspaceQuery) -> String {
    query
        .workspace_code
        .as_deref()
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .unwrap_or(PLATFORM_WORKSPACE_CODE)
        .to_owned()
}

async fn providers(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Query(query): Query<WorkspaceQuery>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .list_providers(&auth.user().user_code, &scope(&query))
        .await
    {
        Ok(providers) => Json(ApiResponse::success(ProvidersResponse {
            providers: providers.into_iter().map(ProviderResponse::from).collect(),
        }))
        .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn save_provider_credentials(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(provider_id): Path<String>,
    Json(request): Json<SaveProviderCredentialsRequest>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .save_provider_credentials(
            &auth.user().user_code,
            &provider_id,
            &request.client_id,
            request.client_secret,
        )
        .await
    {
        Ok(provider) => Json(ApiResponse::success(ProviderResponse::from(provider))).into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn clear_provider_credentials(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(provider_id): Path<String>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .clear_provider_credentials(&auth.user().user_code, &provider_id)
        .await
    {
        Ok(provider) => Json(ApiResponse::success(ProviderResponse::from(provider))).into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn list_accounts(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Query(query): Query<WorkspaceQuery>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .list_accounts(&auth.user().user_code, &scope(&query))
        .await
    {
        Ok(accounts) => Json(ApiResponse::success(AccountsResponse {
            accounts: accounts.into_iter().map(AccountResponse::from).collect(),
        }))
        .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn start_authorization(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Query(query): Query<WorkspaceQuery>,
    Json(request): Json<StartAuthorizationRequest>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .start_authorization(
            &auth.user().user_code,
            &scope(&query),
            request.provider_id.trim(),
            request.requested_scopes,
            request.target_account_code.as_deref(),
        )
        .await
    {
        Ok(session) => (
            StatusCode::CREATED,
            Json(ApiResponse::success(AuthorizationSessionResponse::from(
                session,
            ))),
        )
            .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn authorization_state(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(session_id): Path<String>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .authorization_state(&auth.user().user_code, &session_id)
        .await
    {
        Ok(authorization) => Json(ApiResponse::success(AuthorizationStateResponse::from(
            authorization,
        )))
        .into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn set_default(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Query(query): Query<WorkspaceQuery>,
    Path(account_code): Path<String>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .set_default(&auth.user().user_code, &scope(&query), account_code.trim())
        .await
    {
        Ok(account) => Json(ApiResponse::success(AccountResponse::from(account))).into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn disconnect(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Query(query): Query<WorkspaceQuery>,
    Path(account_code): Path<String>,
    raw_query: Query<DisconnectQuery>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    match state
        .external_accounts
        .disconnect(
            &auth.user().user_code,
            &scope(&query),
            account_code.trim(),
            raw_query.force.unwrap_or(false),
        )
        .await
    {
        Ok(result) => Json(ApiResponse::success(DisconnectResponse::from(result))).into_response(),
        Err(error) => error_response(&error, locale),
    }
}

async fn oauth_callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<CallbackQuery>,
) -> Response {
    let locale = SupportedLocale::from_request(
        headers
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    );
    let outcome = state
        .external_accounts
        .handle_oauth_callback_with_locale(
            query.state.as_deref(),
            query.code.as_deref(),
            query.error.as_deref(),
            query.error_description.as_deref(),
            locale.as_str(),
        )
        .await;
    let (status, title, body) = match outcome {
        OAuthCallbackOutcome::Completed(account) => (
            StatusCode::OK,
            t!("external_account.callback.success_title", locale = locale).into_owned(),
            t!(
                "external_account.callback.success_body",
                locale = locale,
                label = account.display_label
            ),
        ),
        OAuthCallbackOutcome::Failed(message) => (
            StatusCode::BAD_REQUEST,
            t!("external_account.callback.failed_title", locale = locale).into_owned(),
            t!(
                "external_account.callback.failed_body",
                locale = locale,
                reason = message
            ),
        ),
        OAuthCallbackOutcome::Expired => (
            StatusCode::GONE,
            t!("external_account.callback.expired_title", locale = locale).into_owned(),
            t!("external_account.callback.expired_body", locale = locale).into_owned(),
        ),
        OAuthCallbackOutcome::Rejected => (
            StatusCode::BAD_REQUEST,
            t!("external_account.callback.rejected_title", locale = locale).into_owned(),
            t!("external_account.callback.rejected_body", locale = locale).into_owned(),
        ),
    };
    let hint = t!("external_account.callback.close_hint", locale = locale).into_owned();
    let page = callback_page(&locale.to_string(), &title, &body, &hint);
    (
        status,
        [(
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; style-src 'unsafe-inline'",
        )],
        [(header::CONTENT_TYPE, "text/html; charset=utf-8")],
        Html(page),
    )
        .into_response()
}

/// Minimal static page. Every interpolated value is HTML-escaped; the only
/// script-less inline style keeps the content-security policy strict.
fn callback_page(lang: &str, title: &str, body: &str, hint: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"{lang}\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"robots\" content=\"noindex, nofollow\">\n\
         <title>{title}</title>\n\
         <style>\n\
         body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;\
         background:#f6f7f9;color:#1f2329;font-family:-apple-system,BlinkMacSystemFont,\"Segoe UI\",\
         \"PingFang SC\",\"Microsoft YaHei\",sans-serif}}\n\
         main{{max-width:520px;margin:24px;padding:40px 44px;background:#fff;border-radius:16px;\
         box-shadow:0 8px 30px rgba(0,0,0,.06);text-align:center}}\n\
         h1{{font-size:22px;margin:0 0 12px}}\n\
         p{{font-size:15px;line-height:1.6;margin:0;color:#4b5260;word-break:break-word}}\n\
         .hint{{margin-top:20px;font-size:13px;color:#8a909c}}\n\
         </style>\n</head>\n<body>\n<main>\n<h1>{title}</h1>\n<p>{body}</p>\n\
         <p class=\"hint\">{hint}</p>\n</main>\n</body>\n</html>\n",
        lang = escape_html(lang),
        title = escape_html(title),
        body = escape_html(body),
        hint = escape_html(hint),
    )
}

fn escape_html(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn error_response(error: &ExternalAccountServiceError, locale: SupportedLocale) -> Response {
    use ExternalAccountServiceError as Error;
    // The revocation failure carries structured data for the force prompt,
    // so it cannot use the shared empty-data error envelope.
    if let Error::RevokeFailed {
        account_code,
        source,
    } = error
    {
        let reason = revoke_failure_reason(source, locale);
        return (
            StatusCode::CONFLICT,
            Json(ApiResponse {
                code: "EXTERNAL_ACCOUNT_REVOKE_FAILED",
                message: t!(
                    "external_account.error.revoke_failed",
                    locale = locale,
                    account = account_code,
                    reason = reason
                ),
                data: RevokeFailedResponse {
                    account_code: account_code.clone(),
                    force_available: true,
                    reason,
                },
            }),
        )
            .into_response();
    }
    let (status, code, message) = error_parts(error, locale);
    (status, Json(ApiResponse::error(code, message))).into_response()
}

/// User-facing reason of a failed revocation: the translated message of the
/// underlying failure. A nested revocation failure (never produced by the
/// service) renders as text so the recursion stays bounded.
fn revoke_failure_reason(source: &ExternalAccountServiceError, locale: SupportedLocale) -> String {
    match source {
        ExternalAccountServiceError::RevokeFailed { .. } => source.to_string(),
        other => error_parts(other, locale).2,
    }
}

fn error_parts(
    error: &ExternalAccountServiceError,
    locale: SupportedLocale,
) -> (StatusCode, &'static str, String) {
    use ExternalAccountServiceError as Error;
    match error {
        Error::ProviderNotFound => (
            StatusCode::NOT_FOUND,
            "EXTERNAL_ACCOUNT_PROVIDER_NOT_FOUND",
            t!("external_account.error.provider_not_found", locale = locale).into_owned(),
        ),
        Error::EngineNotInstalled => (
            StatusCode::CONFLICT,
            "EXTERNAL_ACCOUNT_ENGINE_NOT_INSTALLED",
            t!(
                "external_account.error.engine_not_installed",
                locale = locale
            )
            .into_owned(),
        ),
        Error::ClientCredentialsRequired { provider_id } => (
            StatusCode::CONFLICT,
            "EXTERNAL_ACCOUNT_CLIENT_CREDENTIALS_REQUIRED",
            t!(
                "external_account.error.client_credentials_required",
                locale = locale,
                provider = provider_id
            ),
        ),
        Error::EngineUnavailable(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            "EXTERNAL_ACCOUNT_RUNTIME_UNAVAILABLE",
            t!(
                "external_account.error.runtime_unavailable",
                locale = locale
            )
            .into_owned(),
        ),
        Error::Forbidden => (
            StatusCode::FORBIDDEN,
            "EXTERNAL_ACCOUNT_FORBIDDEN",
            t!("external_account.error.forbidden", locale = locale).into_owned(),
        ),
        Error::AccountNotFound => (
            StatusCode::NOT_FOUND,
            "EXTERNAL_ACCOUNT_NOT_FOUND",
            t!("external_account.error.account_not_found", locale = locale).into_owned(),
        ),
        Error::SessionNotFound => (
            StatusCode::NOT_FOUND,
            "EXTERNAL_ACCOUNT_SESSION_NOT_FOUND",
            t!("external_account.error.session_not_found", locale = locale).into_owned(),
        ),
        Error::SessionExpired => (
            StatusCode::GONE,
            "EXTERNAL_ACCOUNT_SESSION_EXPIRED",
            t!("external_account.error.session_expired", locale = locale).into_owned(),
        ),
        Error::SessionRejected => (
            StatusCode::BAD_REQUEST,
            "EXTERNAL_ACCOUNT_STATE_REJECTED",
            t!("external_account.error.state_rejected", locale = locale).into_owned(),
        ),
        Error::NotConnected { account_kind } => (
            StatusCode::NOT_FOUND,
            "EXTERNAL_ACCOUNT_NOT_CONNECTED",
            t!(
                "external_account.error.not_connected",
                locale = locale,
                kind = account_kind
            ),
        ),
        Error::InsufficientScopes {
            account_kind,
            missing_scopes,
        } => (
            StatusCode::CONFLICT,
            "EXTERNAL_ACCOUNT_INSUFFICIENT_SCOPES",
            t!(
                "external_account.error.insufficient_scopes",
                locale = locale,
                kind = account_kind,
                scopes = missing_scopes.join(", ")
            ),
        ),
        Error::ReauthorizationRequired {
            account_code,
            reason,
        } => (
            StatusCode::CONFLICT,
            "EXTERNAL_ACCOUNT_REAUTHORIZATION_REQUIRED",
            t!(
                "external_account.error.reauthorization_required",
                locale = locale,
                account = account_code,
                reason = reason
            ),
        ),
        // Reached only as the `source` of another revocation failure; the
        // structured top-level response is built in `error_response`.
        Error::RevokeFailed {
            account_code,
            source,
        } => (
            StatusCode::CONFLICT,
            "EXTERNAL_ACCOUNT_REVOKE_FAILED",
            t!(
                "external_account.error.revoke_failed",
                locale = locale,
                account = account_code,
                reason = revoke_failure_reason(source, locale)
            ),
        ),
        Error::InvalidRequest(message) => (
            StatusCode::BAD_REQUEST,
            "EXTERNAL_ACCOUNT_REQUEST_INVALID",
            t!(
                "external_account.error.request_invalid",
                locale = locale,
                message = message
            ),
        ),
        Error::Provider(message) => (
            StatusCode::BAD_GATEWAY,
            "EXTERNAL_ACCOUNT_PROVIDER_FAILED",
            t!(
                "external_account.error.provider_failed",
                locale = locale,
                message = message
            ),
        ),
        Error::RateLimited => (
            StatusCode::TOO_MANY_REQUESTS,
            "EXTERNAL_ACCOUNT_RATE_LIMITED",
            t!("external_account.error.rate_limited", locale = locale).into_owned(),
        ),
        Error::EncryptionUnavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "EXTERNAL_ACCOUNT_ENCRYPTION_UNAVAILABLE",
            t!(
                "external_account.error.encryption_unavailable",
                locale = locale
            )
            .into_owned(),
        ),
        Error::Storage => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "EXTERNAL_ACCOUNT_STORAGE_FAILED",
            t!("external_account.error.storage_failed", locale = locale).into_owned(),
        ),
    }
}
