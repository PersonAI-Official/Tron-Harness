use crate::{
    app::AppState,
    application::profile::ProfileRegistryError,
    response::{ApiResponse, EmptyData},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post},
};
use serde::Deserialize;
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/bootstrap/status", get(bootstrap_status))
        .route(
            "/api/v1/profiles/active/preferences",
            patch(update_preferences),
        )
        .route("/api/v1/profiles", get(list_profiles).post(create))
        .route(
            "/api/v1/profiles/{profile_id}/activate",
            post(activate_profile),
        )
        .route(
            "/api/v1/profiles/{profile_id}",
            delete(remove_profile).patch(update),
        )
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePreferencesRequest {
    time_zone: String,
}

fn request_locale(headers: &HeaderMap) -> String {
    crate::shared::locale::resolve_request_locale(
        headers
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    )
}

#[utoipa::path(patch, path = "/api/v1/profiles/active/preferences", request_body = UpdatePreferencesRequest,
    responses((status = 200, description = "User time zone saved"), (status = 400, description = "Invalid IANA time zone")), tag = "Profiles")]
pub async fn update_preferences(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<UpdatePreferencesRequest>,
) -> Response {
    let locale = request_locale(&headers);
    let context = match state.profiles.current_context() {
        Ok(context) => context,
        Err(error) => return profile_error_response(error, &locale),
    };
    if request.time_zone.trim().parse::<chrono_tz::Tz>().is_err() {
        return generic_profile_error(
            StatusCode::BAD_REQUEST,
            "LOCAL_PROFILE_INVALID_TIME_ZONE",
            tron_i18n::t!("profiles.invalid_time_zone", locale = &locale),
        );
    }
    match state
        .profiles
        .set_time_zone(&context.profile_id, &request.time_zone)
    {
        Ok(time_zone) => Json(ApiResponse::success(
            serde_json::json!({"timeZone": time_zone}),
        ))
        .into_response(),
        Err(error) => profile_error_response(error, &locale),
    }
}

async fn bootstrap_status(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let locale = request_locale(&headers);
    match state.profiles.bootstrap_status() {
        Ok(status) => Json(ApiResponse::success(status)).into_response(),
        Err(error) => profile_error_response(error, &locale),
    }
}

async fn list_profiles(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let locale = request_locale(&headers);
    match state.profiles.list() {
        Ok(records) => Json(ApiResponse::success(records)).into_response(),
        Err(error) => profile_error_response(error, &locale),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EditProfile {
    display_name: String,
    avatar_url: Option<String>,
}

fn result(value: Result<String, ProfileRegistryError>, headers: HeaderMap) -> Response {
    match value {
        Ok(id) => Json(ApiResponse::success(serde_json::json!({"profileId":id}))).into_response(),
        Err(e) => profile_error_response(e, &request_locale(&headers)),
    }
}
async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(input): Json<EditProfile>,
) -> Response {
    result(
        state
            .profiles
            .save(None, &input.display_name, input.avatar_url.as_deref()),
        headers,
    )
}
async fn update(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<EditProfile>,
) -> Response {
    result(
        state
            .profiles
            .save(Some(&id), &input.display_name, input.avatar_url.as_deref()),
        headers,
    )
}
async fn activate_profile(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    result(state.profiles.change(&id, false), headers)
}
async fn remove_profile(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    result(state.profiles.change(&id, true), headers)
}
fn profile_error_response(error: ProfileRegistryError, locale: &str) -> Response {
    let (status, code, message) = match error {
        ProfileRegistryError::ProfileNotFound(profile_id) => (
            StatusCode::NOT_FOUND,
            "LOCAL_PROFILE_NOT_FOUND",
            tron_i18n::t!(
                "profiles.not_found",
                locale = locale,
                profile_id = profile_id
            ),
        ),
        ProfileRegistryError::InvalidInput(field) => (
            StatusCode::BAD_REQUEST,
            "LOCAL_PROFILE_INVALID",
            tron_i18n::t!("profiles.invalid_input", locale = locale, field = field),
        ),
        ProfileRegistryError::Storage(_) | ProfileRegistryError::LockPoisoned => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "LOCAL_PROFILE_REGISTRY_FAILED",
            tron_i18n::t!("profiles.registry_failed", locale = locale).into_owned(),
        ),
    };
    generic_profile_error(status, code, message)
}

fn generic_profile_error(
    status: StatusCode,
    code: &'static str,
    message: impl Into<String>,
) -> Response {
    (
        status,
        Json(ApiResponse::<EmptyData>::error(code, message.into())),
    )
        .into_response()
}
