//! Local profile context. Remote pairing is enforced by the listener middleware.
use axum::{
    extract::{FromRequestParts, Request, State},
    http::{header, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::{
    application::profile::{CurrentProfileContext, ProfileRegistryError, ProfileRegistryService},
    domain::auth::{AccessTokenIdentity, AuthMethod, AuthenticatedUser, CurrentSession},
    shared::{
        auth_holder::{AuthHolder, AuthHolderContext},
        locale::resolve_request_locale,
    },
};

#[derive(Debug, Clone)]
pub struct RequestAuthContext {
    pub access_token: String,
    pub locale: String,
    pub session: CurrentSession,
    pub token_identity: AccessTokenIdentity,
}

impl RequestAuthContext {
    pub fn from_profile(context: &CurrentProfileContext, locale: String) -> Self {
        let user = AuthenticatedUser {
            avatar_url: None,
            user_code: context.profile_id.clone(),
            username: context.display_name.clone(),
            display_name: context.display_name.clone(),
            email: String::new(),
        };
        Self {
            access_token: String::new(),
            locale,
            session: CurrentSession {
                authenticated: true,
                auth_method: AuthMethod::Internal,
                provider: None,
                user,
            },
            token_identity: AccessTokenIdentity {
                user_code: context.profile_id.clone(),
                session_code: format!("LOCAL-PROFILE-{}", context.profile_id),
                auth_method: AuthMethod::Internal,
                provider_code: None,
            },
        }
    }

    pub fn user(&self) -> &AuthenticatedUser {
        &self.session.user
    }

    pub fn holder_context(&self) -> AuthHolderContext {
        AuthHolderContext {
            access_token: self.access_token.clone(),
            locale: self.locale.clone(),
            session: self.session.clone(),
            token_identity: self.token_identity.clone(),
        }
    }
}

impl<S> FromRequestParts<S> for RequestAuthContext
where
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        parts
            .extensions
            .get::<Self>()
            .cloned()
            .ok_or_else(profile_required_response)
    }
}

pub async fn require_profile(
    State(profiles): State<ProfileRegistryService>,
    mut request: Request,
    next: Next,
) -> Response {
    let context = match profiles.current_context() {
        Ok(context) => context,
        Err(ProfileRegistryError::ProfileNotFound(_)) => return profile_required_response(),
        Err(_) => return profile_registry_error_response(),
    };
    let locale = resolve_request_locale(
        request
            .headers()
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    );
    let auth = RequestAuthContext::from_profile(&context, locale);
    request.extensions_mut().insert(context);
    request.extensions_mut().insert(auth.clone());
    AuthHolder::scope(auth.holder_context(), next.run(request)).await
}

fn profile_required_response() -> Response {
    (
        axum::http::StatusCode::CONFLICT,
        axum::Json(
            crate::response::ApiResponse::<crate::response::EmptyData>::error(
                "LOCAL_PROFILE_REQUIRED",
                "select a local profile before using this resource",
            ),
        ),
    )
        .into_response()
}

fn profile_registry_error_response() -> Response {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        axum::Json(
            crate::response::ApiResponse::<crate::response::EmptyData>::error(
                "LOCAL_PROFILE_REGISTRY_FAILED",
                "the active local profile could not be resolved",
            ),
        ),
    )
        .into_response()
}
