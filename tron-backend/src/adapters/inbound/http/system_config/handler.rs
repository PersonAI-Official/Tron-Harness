use axum::{
    Json,
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
};

use crate::{
    app::AppState, application::system_config::SystemConfigService, response::ApiResponse,
};

use super::{error_mapper::system_config_error_response, request::UpdateSystemConfigRequest};

fn request_locale(headers: &HeaderMap) -> String {
    crate::shared::locale::resolve_request_locale(
        headers
            .get(axum::http::header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    )
}

pub async fn get_system_config(
    State(service): State<SystemConfigService>,
    headers: HeaderMap,
) -> Response {
    let locale = request_locale(&headers);
    match service.get() {
        Ok(document) => Json(ApiResponse::success(document)).into_response(),
        Err(error) => system_config_error_response(error, &locale),
    }
}

pub async fn update_system_config(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<UpdateSystemConfigRequest>,
) -> Response {
    let locale = request_locale(&headers);
    match state.system_config.update(
        &request.revision,
        request.changes,
        request.confirm_migration,
    ) {
        Ok(result) => Json(ApiResponse::success(result)).into_response(),
        Err(error) => system_config_error_response(error, &locale),
    }
}

#[derive(serde::Serialize)]
#[serde(transparent)]
pub struct ShortcutDefaultsResponse(
    std::collections::BTreeMap<String, crate::application::system_config::ShortcutBinding>,
);

pub async fn get_shortcut_defaults(
    State(service): State<SystemConfigService>,
    headers: HeaderMap,
) -> Response {
    let locale = request_locale(&headers);
    match service.shortcut_defaults() {
        Ok(defaults) => {
            Json(ApiResponse::success(ShortcutDefaultsResponse(defaults))).into_response()
        }
        Err(error) => system_config_error_response(error, &locale),
    }
}
