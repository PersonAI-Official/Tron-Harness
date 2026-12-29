use axum::{
    Json, Router,
    extract::{ConnectInfo, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use serde::{Deserialize, Serialize};

use crate::{
    app::AppState,
    domain::directory::{DirectoryError, DirectoryView},
    response::{ApiResponse, EmptyData},
    shared::locale::SupportedLocale,
};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/directories", get(list).post(register))
        .route("/api/v1/directories/pick", post(pick))
        .route("/api/v1/directories/pick-path", post(pick_path))
        .route(
            "/api/v1/directories/{directory_code}/archive-sessions",
            post(archive_sessions),
        )
        .route(
            "/api/v1/directories/{directory_code}/archive",
            post(archive),
        )
        .route("/api/v1/directories/browse", get(browse))
        .route("/api/v1/directories/reorder", axum::routing::put(reorder))
        .route(
            "/api/v1/directories/{directory_code}",
            patch(update).delete(delete),
        )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListRequest {
    workspace_code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RegisterRequest {
    workspace_code: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateDirectoryRequest {
    name: Option<String>,
    path: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReorderDirectoriesRequest {
    workspace_code: String,
    directory_codes: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListDirectoryResponse {
    directory_code: String,
    workspace_code: String,
    execution_host: String,
    path: String,
    name: String,
    parent_directory_code: Option<String>,
    available: bool,
    sort_order: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RegisterDirectoryResponse {
    directory_code: String,
    workspace_code: String,
    execution_host: String,
    path: String,
    name: String,
    parent_directory_code: Option<String>,
    available: bool,
    sort_order: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickDirectoryResponse {
    directory_code: String,
    workspace_code: String,
    execution_host: String,
    path: String,
    name: String,
    parent_directory_code: Option<String>,
    available: bool,
    sort_order: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveDirectoryResponse {
    session_codes: Vec<String>,
}

impl From<DirectoryView> for ListDirectoryResponse {
    fn from(value: DirectoryView) -> Self {
        Self {
            directory_code: value.directory_code,
            workspace_code: value.workspace_code,
            execution_host: value.execution_host,
            path: value.path,
            name: value.name,
            parent_directory_code: value.parent_directory_code,
            available: value.available,
            sort_order: value.sort_order,
        }
    }
}

impl From<DirectoryView> for RegisterDirectoryResponse {
    fn from(value: DirectoryView) -> Self {
        Self {
            directory_code: value.directory_code,
            workspace_code: value.workspace_code,
            execution_host: value.execution_host,
            path: value.path,
            name: value.name,
            parent_directory_code: value.parent_directory_code,
            available: value.available,
            sort_order: value.sort_order,
        }
    }
}
impl From<DirectoryView> for PickDirectoryResponse {
    fn from(value: DirectoryView) -> Self {
        Self {
            directory_code: value.directory_code,
            workspace_code: value.workspace_code,
            execution_host: value.execution_host,
            path: value.path,
            name: value.name,
            parent_directory_code: value.parent_directory_code,
            available: value.available,
            sort_order: value.sort_order,
        }
    }
}

async fn list(
    State(state): State<AppState>,
    Query(request): Query<ListRequest>,
    headers: HeaderMap,
) -> Response {
    match state.directories.list(&request.workspace_code) {
        Ok(items) => Json(ApiResponse::protocol_success(
            items
                .into_iter()
                .map(ListDirectoryResponse::from)
                .collect::<Vec<_>>(),
        ))
        .into_response(),
        Err(error) => error_response(error, &headers),
    }
}

async fn register(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<RegisterRequest>,
) -> Response {
    match state
        .directories
        .register(&request.workspace_code, &request.path)
    {
        Ok(item) => (
            StatusCode::CREATED,
            Json(ApiResponse::protocol_success(
                RegisterDirectoryResponse::from(item),
            )),
        )
            .into_response(),
        Err(error) => error_response(error, &headers),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BrowseRequest {
    workspace_code: String,
    path: Option<String>,
}
#[derive(Serialize)]
struct BrowseEntry {
    name: String,
    path: String,
}
#[derive(Serialize)]
struct BrowseResponse {
    path: String,
    parent: Option<String>,
    entries: Vec<BrowseEntry>,
}
async fn browse(
    State(state): State<AppState>,
    Query(request): Query<BrowseRequest>,
    headers: HeaderMap,
) -> Response {
    match state
        .directories
        .browse(&request.workspace_code, request.path.as_deref())
    {
        Ok(page) => Json(ApiResponse::protocol_success(BrowseResponse {
            path: page.path,
            parent: page.parent,
            entries: page
                .entries
                .into_iter()
                .map(|entry| BrowseEntry {
                    name: entry.name,
                    path: entry.path,
                })
                .collect(),
        }))
        .into_response(),
        Err(error) => error_response(error, &headers),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PickDirectoryRequest {
    workspace_code: String,
}

async fn pick(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(request): Json<PickDirectoryRequest>,
) -> Response {
    let locale = match native_picker_locale(peer, &headers) {
        Ok(locale) => locale,
        Err(response) => return *response,
    };
    match state
        .directories
        .pick_and_register(&request.workspace_code, locale.as_str())
        .await
    {
        Ok(item) => Json(ApiResponse::protocol_success(
            item.map(PickDirectoryResponse::from),
        ))
        .into_response(),
        Err(error) => error_response(error, &headers),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PickDirectoryPathRequest {
    workspace_code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PickDirectoryPathResponse {
    path: Option<String>,
}

async fn pick_path(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<std::net::SocketAddr>,
    headers: HeaderMap,
    Json(request): Json<PickDirectoryPathRequest>,
) -> Result<Json<ApiResponse<PickDirectoryPathResponse>>, Response> {
    let locale = native_picker_locale(peer, &headers).map_err(|response| *response)?;
    let path = state
        .directories
        .pick_path(&request.workspace_code, locale.as_str())
        .await
        .map_err(|error| error_response(error, &headers))?;
    Ok(Json(ApiResponse::protocol_success(
        PickDirectoryPathResponse { path },
    )))
}

fn native_picker_locale(
    peer: std::net::SocketAddr,
    headers: &HeaderMap,
) -> Result<SupportedLocale, Box<Response>> {
    // This opens a dialog on the execution machine, so only a local browser may
    // invoke it. The custom header prevents cross-origin simple form requests.
    let locale = SupportedLocale::from_request(
        headers
            .get("accept-language")
            .and_then(|value| value.to_str().ok()),
    );
    let local_origin = headers
        .get("origin")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| url::Url::parse(value).ok())
        .is_some_and(|url| {
            matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some_and(|host| {
                    host == "localhost"
                        || host
                            .trim_matches(['[', ']'])
                            .parse::<std::net::IpAddr>()
                            .is_ok_and(|ip| ip.is_loopback())
                })
        });
    if !peer.ip().is_loopback()
        || !local_origin
        || headers
            .get("x-tron-native-picker")
            .and_then(|v| v.to_str().ok())
            != Some("1")
    {
        return Err(Box::new(
            (
                StatusCode::FORBIDDEN,
                Json(ApiResponse::protocol_error(
                    "DIRECTORY_PICKER_LOCAL_ONLY",
                    tron_i18n::t!("tron.directory.picker_local_only", locale = locale),
                )),
            )
                .into_response(),
        ));
    }
    Ok(locale)
}

async fn update(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
    Json(request): Json<UpdateDirectoryRequest>,
) -> Response {
    match state
        .directories
        .update(&code, request.name.as_deref(), request.path.as_deref())
    {
        Ok(()) => Json(ApiResponse::protocol_success(EmptyData {})).into_response(),
        Err(error) => error_response(error, &headers),
    }
}

async fn reorder(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ReorderDirectoriesRequest>,
) -> Response {
    match state
        .directories
        .reorder(&request.workspace_code, request.directory_codes)
    {
        Ok(()) => Json(ApiResponse::protocol_success(EmptyData {})).into_response(),
        Err(error) => error_response(error, &headers),
    }
}

async fn archive_sessions(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    match tokio::task::spawn_blocking(move || {
        state.directories.archive_sessions(&code, &state.chats)
    })
    .await
    {
        Ok(Ok(session_codes)) => Json(ApiResponse::protocol_success(ArchiveDirectoryResponse {
            session_codes,
        }))
        .into_response(),
        Ok(Err(crate::application::directory::DirectoryArchiveError::Directory(error))) => {
            error_response(error, &headers)
        }
        Ok(Err(crate::application::directory::DirectoryArchiveError::Chat(error))) => {
            crate::adapters::inbound::http::chats::error_mapper::chat_error_response(error)
        }
        Err(_) => error_response(DirectoryError::StorageFailure, &headers),
    }
}

async fn archive(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    match tokio::task::spawn_blocking(move || state.directories.archive(&code, &state.chats)).await
    {
        Ok(Ok(session_codes)) => Json(ApiResponse::protocol_success(ArchiveDirectoryResponse {
            session_codes,
        }))
        .into_response(),
        Ok(Err(crate::application::directory::DirectoryArchiveError::Directory(error))) => {
            error_response(error, &headers)
        }
        Ok(Err(crate::application::directory::DirectoryArchiveError::Chat(error))) => {
            crate::adapters::inbound::http::chats::error_mapper::chat_error_response(error)
        }
        Err(_) => error_response(DirectoryError::StorageFailure, &headers),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeleteDirectoryResponse {
    session_codes: Vec<String>,
}

async fn delete(
    State(state): State<AppState>,
    Path(code): Path<String>,
    headers: HeaderMap,
) -> Response {
    match tokio::task::spawn_blocking(move || state.directories.delete(&code, &state.chats)).await {
        Ok(Ok(session_codes)) => Json(ApiResponse::protocol_success(DeleteDirectoryResponse {
            session_codes,
        }))
        .into_response(),
        Ok(Err(crate::application::directory::DirectoryArchiveError::Directory(error))) => {
            error_response(error, &headers)
        }
        Ok(Err(crate::application::directory::DirectoryArchiveError::Chat(error))) => {
            crate::adapters::inbound::http::chats::error_mapper::chat_error_response(error)
        }
        Err(_) => error_response(DirectoryError::StorageFailure, &headers),
    }
}

pub(crate) fn error_response(error: DirectoryError, headers: &HeaderMap) -> Response {
    let locale = SupportedLocale::from_request(
        headers
            .get("accept-language")
            .and_then(|value| value.to_str().ok()),
    );
    use tron_i18n::t;
    let (status, code) = match error {
        DirectoryError::WorkspaceInvalid => {
            (StatusCode::BAD_REQUEST, "DIRECTORY_WORKSPACE_INVALID")
        }
        DirectoryError::PathInvalid => (StatusCode::BAD_REQUEST, "DIRECTORY_PATH_INVALID"),
        DirectoryError::PathConflict => (StatusCode::CONFLICT, "DIRECTORY_PATH_CONFLICT"),
        DirectoryError::NameInvalid => (StatusCode::BAD_REQUEST, "DIRECTORY_NAME_INVALID"),
        DirectoryError::OrderInvalid => (StatusCode::BAD_REQUEST, "DIRECTORY_ORDER_INVALID"),
        DirectoryError::NotFound => (StatusCode::NOT_FOUND, "DIRECTORY_NOT_FOUND"),
        DirectoryError::PickerBusy => (StatusCode::CONFLICT, "DIRECTORY_PICKER_BUSY"),
        DirectoryError::PickerUnavailable => (
            StatusCode::SERVICE_UNAVAILABLE,
            "DIRECTORY_PICKER_UNAVAILABLE",
        ),
        DirectoryError::StorageFailure => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "DIRECTORY_STORAGE_FAILED",
        ),
    };
    let message = match code {
        "DIRECTORY_WORKSPACE_INVALID" => {
            t!("tron.directory.workspace_invalid", locale = locale)
        }
        "DIRECTORY_PATH_INVALID" => {
            t!("tron.directory.path_invalid", locale = locale)
        }
        "DIRECTORY_PATH_CONFLICT" => {
            t!("tron.directory.path_conflict", locale = locale)
        }
        "DIRECTORY_NAME_INVALID" => {
            t!("tron.directory.name_invalid", locale = locale)
        }
        "DIRECTORY_ORDER_INVALID" => {
            t!("tron.directory.order_invalid", locale = locale)
        }
        "DIRECTORY_NOT_FOUND" => t!("tron.directory.not_found", locale = locale),
        "DIRECTORY_PICKER_BUSY" => t!("tron.directory.picker_busy", locale = locale),
        "DIRECTORY_PICKER_UNAVAILABLE" => {
            t!("tron.directory.picker_unavailable", locale = locale)
        }
        _ => t!("tron.directory.storage_failed", locale = locale),
    };
    (status, Json(ApiResponse::protocol_error(code, message))).into_response()
}
