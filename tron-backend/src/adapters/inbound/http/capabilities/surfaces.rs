//! Capability surface HTTP endpoints (`/api/v1/capabilities/surfaces`, pack
//! tools, iframe bundles, SSE events and host permission grants).
//!
//! Every endpoint has its own HTTP response DTO; the application-layer structs
//! are never serialized straight to the wire. Error messages are localized via
//! `tron_i18n`, and internal diagnostics stay in server logs.
use crate::{
    app::AppState,
    application::agent::framework_runtime::{
        CapabilityPackAgentInfo, CapabilitySurface, SurfaceIframeBundle,
    },
    application::capability::{
        CapabilitySurfaceService, PackEvent, SurfaceApiError,
        surface_runtime::{SurfaceInvalidRequest, SurfacePermissions},
    },
    response::ApiResponse,
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderValue, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::convert::Infallible;
use std::time::Duration;

const CACHE_NO_STORE: (header::HeaderName, &str) = (header::CACHE_CONTROL, "no-store");

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/capabilities/surfaces", get(list_surfaces))
        .route(
            "/api/v1/capabilities/packs/{id}/ui/{*asset}",
            get(serve_surface_asset),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/avatars/{avatar_id}",
            get(serve_pack_avatar_asset),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/surfaces/{surface}",
            get(serve_iframe_bundle),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/events",
            get(stream_pack_events),
        )
        .route("/api/v1/capabilities/packs/{id}/tools", get(list_tools))
        .route(
            "/api/v1/capabilities/packs/{id}/tools/{tool_name}/invoke",
            post(invoke_tool),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/backend-call",
            post(backend_call),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/permissions",
            get(get_permissions).put(update_permissions),
        )
}

// ---------------------------------------------------------------------------
// HTTP response DTOs
// ---------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceCatalogResponse {
    packs: Vec<SurfacePackResponse>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfacePackResponse {
    pack_id: String,
    name: String,
    version: String,
    digest: String,
    entry: Option<String>,
    style: Option<String>,
    surfaces: Vec<SurfaceDescriptorResponse>,
    permissions: Vec<String>,
    grants: Vec<String>,
    agents: Vec<SurfaceAgentResponse>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceDescriptorResponse {
    id: String,
    slot: String,
    mode: String,
    title: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    order: i64,
    keep_alive: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    scopes: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    match_tools: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    message_roles: Vec<String>,
    placement: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    entry: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceAgentResponse {
    code: String,
    name: BTreeMap<String, String>,
    description: BTreeMap<String, String>,
    group_name: Option<String>,
    role_prompt: String,
    bind_pack_tools: bool,
    bind_pack_mcp: bool,
    bind_pack_skills: bool,
}

impl From<CapabilitySurface> for SurfaceDescriptorResponse {
    fn from(surface: CapabilitySurface) -> Self {
        Self {
            id: surface.id,
            slot: surface.slot,
            mode: surface.mode,
            title: surface.title,
            icon: surface.icon,
            order: surface.order,
            keep_alive: surface.keep_alive,
            scopes: surface.scopes,
            match_tools: surface.match_tools,
            message_roles: surface.message_roles,
            placement: surface.placement,
            entry: surface.entry,
        }
    }
}

impl From<CapabilityPackAgentInfo> for SurfaceAgentResponse {
    fn from(agent: CapabilityPackAgentInfo) -> Self {
        Self {
            code: agent.code,
            name: agent.name,
            description: agent.description,
            group_name: agent.group_name,
            role_prompt: agent.role_prompt,
            bind_pack_tools: agent.bind_pack_tools,
            bind_pack_mcp: agent.bind_pack_mcp,
            bind_pack_skills: agent.bind_pack_skills,
        }
    }
}

impl From<crate::application::capability::surface_runtime::SurfaceCatalog>
    for SurfaceCatalogResponse
{
    fn from(catalog: crate::application::capability::surface_runtime::SurfaceCatalog) -> Self {
        Self {
            packs: catalog
                .packs
                .into_iter()
                .map(|pack| SurfacePackResponse {
                    pack_id: pack.pack_id,
                    name: pack.name,
                    version: pack.version,
                    digest: pack.digest,
                    entry: pack.entry,
                    style: pack.style,
                    surfaces: pack
                        .surfaces
                        .into_iter()
                        .map(SurfaceDescriptorResponse::from)
                        .collect(),
                    permissions: pack.permissions,
                    grants: pack.grants,
                    agents: pack
                        .agents
                        .into_iter()
                        .map(SurfaceAgentResponse::from)
                        .collect(),
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceToolsResponse {
    tools: Vec<SurfaceToolResponse>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceToolResponse {
    id: String,
    call_name: String,
    description: String,
    input_schema: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
}

impl From<crate::application::capability::surface_runtime::SurfaceToolInfo>
    for SurfaceToolResponse
{
    fn from(tool: crate::application::capability::surface_runtime::SurfaceToolInfo) -> Self {
        Self {
            id: tool.id,
            call_name: tool.call_name,
            description: tool.description,
            input_schema: tool.input_schema,
            category: tool.category,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceToolInvocationResponse {
    tool_name: String,
    call_name: String,
    ok: bool,
    output: Value,
}

impl From<crate::application::capability::surface_runtime::SurfaceToolExecution>
    for SurfaceToolInvocationResponse
{
    fn from(
        execution: crate::application::capability::surface_runtime::SurfaceToolExecution,
    ) -> Self {
        Self {
            tool_name: execution.tool_name,
            call_name: execution.call_name,
            ok: execution.ok,
            output: execution.output,
        }
    }
}

/// `POST .../backend-call` returns the Tier 3 sidecar's raw result value.
#[derive(Serialize)]
#[serde(transparent)]
struct SurfaceBackendCallResponse(Value);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceIframeBundleResponse {
    pack_id: String,
    version: String,
    digest: String,
    surface_id: String,
    title: BTreeMap<String, String>,
    entry: String,
    assets: BTreeMap<String, String>,
}

impl From<SurfaceIframeBundle> for SurfaceIframeBundleResponse {
    fn from(bundle: SurfaceIframeBundle) -> Self {
        Self {
            pack_id: bundle.pack_id,
            version: bundle.version,
            digest: bundle.digest,
            surface_id: bundle.surface_id,
            title: bundle.title,
            entry: bundle.entry,
            assets: bundle.assets,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfacePermissionsResponse {
    pack_id: String,
    declared: Vec<String>,
    grants: Vec<SurfacePermissionGrantResponse>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfacePermissionGrantResponse {
    permission: String,
    granted: bool,
}

impl From<SurfacePermissions> for SurfacePermissionsResponse {
    fn from(permissions: SurfacePermissions) -> Self {
        Self {
            pack_id: permissions.pack_id,
            declared: permissions.declared,
            grants: permissions
                .grants
                .into_iter()
                .map(|grant| SurfacePermissionGrantResponse {
                    permission: grant.permission,
                    granted: grant.granted,
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceReadyEvent {
    pack_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceResyncEvent {
    pack_id: String,
    skipped: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfacePackEventResponse {
    pack_id: String,
    topic: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    call_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ok: Option<bool>,
    timestamp: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<Value>,
}

impl From<PackEvent> for SurfacePackEventResponse {
    fn from(event: PackEvent) -> Self {
        Self {
            pack_id: event.pack_id,
            topic: event.topic,
            tool_name: event.tool_name,
            call_name: event.call_name,
            ok: event.ok,
            timestamp: event.timestamp,
            data: event.data,
        }
    }
}

/// Data carried by the structured indeterminate-outcome error response.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SurfaceIndeterminateData {
    indeterminate: bool,
}

fn surface_service(state: &AppState) -> CapabilitySurfaceService {
    CapabilitySurfaceService::new(
        state.agent_framework.clone(),
        state.surface_grants.clone(),
        state.agent_framework.pack_event_hub(),
    )
}

/// Structured `indeterminate` outcome: the tool may have had side effects and
/// its result is unknown, so clients must not retry blindly.
fn surface_indeterminate(locale: &str) -> Response {
    let message =
        tron_i18n::t!("capability_ui.surface.tool_indeterminate", locale = locale).into_owned();
    (
        StatusCode::GATEWAY_TIMEOUT,
        [CACHE_NO_STORE],
        Json(ApiResponse::<SurfaceIndeterminateData> {
            code: "CAPABILITY_SURFACE_TOOL_INDETERMINATE",
            message,
            data: SurfaceIndeterminateData {
                indeterminate: true,
            },
        }),
    )
        .into_response()
}

fn surface_failure(error: SurfaceApiError, locale: &str) -> Response {
    if let SurfaceApiError::Indeterminate = &error {
        return surface_indeterminate(locale);
    }
    let (status, code, key) = match &error {
        SurfaceApiError::PackUnavailable => (
            StatusCode::NOT_FOUND,
            "CAPABILITY_SURFACE_UNAVAILABLE",
            "capability_ui.surface.unavailable",
        ),
        SurfaceApiError::SurfaceUnavailable => (
            StatusCode::NOT_FOUND,
            "CAPABILITY_SURFACE_NOT_FOUND",
            "capability_ui.surface.not_found",
        ),
        SurfaceApiError::PermissionRequired => (
            StatusCode::FORBIDDEN,
            "CAPABILITY_SURFACE_PERMISSION_REQUIRED",
            "capability_ui.surface.permission_required",
        ),
        SurfaceApiError::ToolNotAllowed => (
            StatusCode::FORBIDDEN,
            "CAPABILITY_SURFACE_TOOL_NOT_ALLOWED",
            "capability_ui.surface.tool_not_allowed",
        ),
        SurfaceApiError::InvalidRequest(reason) => (
            StatusCode::BAD_REQUEST,
            "CAPABILITY_SURFACE_INVALID_REQUEST",
            match reason {
                SurfaceInvalidRequest::Body => "capability_ui.surface.invalid_request",
                SurfaceInvalidRequest::Arguments => "capability_ui.surface.invalid_arguments",
                SurfaceInvalidRequest::Method => "capability_ui.surface.invalid_method",
                SurfaceInvalidRequest::Permission => "capability_ui.surface.invalid_permission",
                SurfaceInvalidRequest::ToolArguments => {
                    "capability_ui.surface.tool_arguments_invalid"
                }
                SurfaceInvalidRequest::Workspace => "capability_ui.surface.invalid_workspace",
            },
        ),
        SurfaceApiError::Indeterminate => unreachable!("handled above"),
        SurfaceApiError::Failed(detail) => {
            tracing::error!(%detail, "capability surface request failed");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "CAPABILITY_SURFACE_FAILED",
                "capability_ui.surface.failed",
            )
        }
    };
    let message = tron_i18n::t!(key, locale = locale).into_owned();
    (
        status,
        [CACHE_NO_STORE],
        Json(ApiResponse::protocol_error(code, message)),
    )
        .into_response()
}

fn internal_failure(locale: &str, detail: impl Into<String>) -> Response {
    surface_failure(SurfaceApiError::Failed(detail.into()), locale)
}

fn success_json<T: serde::Serialize>(value: T) -> Response {
    ([CACHE_NO_STORE], Json(ApiResponse::protocol_success(value))).into_response()
}

async fn list_surfaces(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
) -> Response {
    let service = surface_service(&state);
    match tokio::task::spawn_blocking(move || service.catalog()).await {
        Ok(Ok(catalog)) => success_json(SurfaceCatalogResponse::from(catalog)),
        Ok(Err(error)) => surface_failure(error, &auth.locale),
        Err(error) => internal_failure(&auth.locale, error.to_string()),
    }
}

async fn serve_pack_avatar_asset(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path((id, avatar_id)): Path<(String, String)>,
) -> Response {
    let host = state.agent_framework.clone();
    match tokio::task::spawn_blocking(move || host.pack_avatar_asset(&id, &avatar_id)).await {
        Ok(Ok(Some(asset))) => build_asset_response(asset.content_type, asset.bytes),
        Ok(Ok(None)) => surface_failure(SurfaceApiError::SurfaceUnavailable, &auth.locale),
        Ok(Err(error)) => surface_failure(SurfaceApiError::Failed(error), &auth.locale),
        Err(error) => internal_failure(&auth.locale, error.to_string()),
    }
}

fn build_asset_response(content_type: &'static str, bytes: Vec<u8>) -> Response {
    // Raw UI/avatar assets normally run behind the host runtime. If someone
    // navigates directly to a declared HTML/SVG asset, an opaque sandbox
    // document keeps its inline script off the Tron origin (iframe surfaces
    // are rendered from the base64 bundle + nonce CSP).
    let document = content_type.starts_with("text/html") || content_type.starts_with("image/svg");
    let mut response = (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-store"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response();
    if document {
        response.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:",
            ),
        );
    }
    response
}

async fn serve_surface_asset(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path((id, asset)): Path<(String, String)>,
) -> Response {
    let service = surface_service(&state);
    match tokio::task::spawn_blocking(move || service.asset(&id, &asset)).await {
        Ok(Ok(Some(asset))) => build_asset_response(asset.content_type, asset.bytes),
        Ok(Ok(None)) => surface_failure(SurfaceApiError::SurfaceUnavailable, &auth.locale),
        Ok(Err(error)) => surface_failure(error, &auth.locale),
        Err(error) => internal_failure(&auth.locale, error.to_string()),
    }
}

async fn serve_iframe_bundle(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path((id, surface)): Path<(String, String)>,
) -> Response {
    let service = surface_service(&state);
    match tokio::task::spawn_blocking(move || service.iframe_bundle(&id, &surface)).await {
        Ok(Ok(Some(bundle))) => success_json(SurfaceIframeBundleResponse::from(bundle)),
        Ok(Ok(None)) => surface_failure(SurfaceApiError::SurfaceUnavailable, &auth.locale),
        Ok(Err(error)) => surface_failure(error, &auth.locale),
        Err(error) => internal_failure(&auth.locale, error.to_string()),
    }
}

async fn stream_pack_events(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let host = state.agent_framework.clone();
    if !host.is_pack_active(&id) {
        return surface_failure(SurfaceApiError::PackUnavailable, &auth.locale);
    }
    let mut receiver = host.pack_event_hub().subscribe(&id);
    let stream = async_stream::stream! {
        let ready = serde_json::to_string(&SurfaceReadyEvent { pack_id: id.clone() })
            .unwrap_or_default();
        yield Ok::<_, Infallible>(Event::default().event("ready").data(ready));
        loop {
            match receiver.recv().await {
                Ok(event) => {
                    match serde_json::to_string(&SurfacePackEventResponse::from(event)) {
                        Ok(data) => {
                            yield Ok(Event::default().event("pack-event").data(data));
                        }
                        Err(error) => {
                            tracing::warn!(%error, "capability pack event could not be serialized");
                        }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(pack_id = %id, skipped, "capability pack event subscriber lagged");
                    // Events were dropped: tell the client to resynchronize the
                    // pack state instead of silently presenting stale data.
                    let data = serde_json::to_string(&SurfaceResyncEvent {
                        pack_id: id.clone(),
                        skipped,
                    })
                    .unwrap_or_default();
                    yield Ok(Event::default().event("resync").data(data));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    let mut response = Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response();
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
        .headers_mut()
        .insert("x-accel-buffering", HeaderValue::from_static("no"));
    response
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SurfaceToolQuery {
    /// Workspace selected by the authenticated host bridge. Only an existing,
    /// active workspace is accepted; it scopes variable/account resolution for
    /// direct tool calls (never a workspace named by the pack model output).
    #[serde(default)]
    workspace_code: Option<String>,
}

fn validated_surface_workspace(
    state: &AppState,
    workspace_code: Option<&str>,
) -> Result<Option<String>, SurfaceApiError> {
    let Some(code) = workspace_code.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    match state.workspaces.workspace_is_active(code) {
        Ok(true) => Ok(Some(code.to_owned())),
        _ => Err(SurfaceApiError::InvalidRequest(
            SurfaceInvalidRequest::Workspace,
        )),
    }
}

async fn list_tools(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<SurfaceToolQuery>,
) -> Response {
    let workspace = match validated_surface_workspace(&state, query.workspace_code.as_deref()) {
        Ok(workspace) => workspace,
        Err(error) => return surface_failure(error, &auth.locale),
    };
    let service = surface_service(&state);
    let user_code = auth.user().user_code.clone();
    match service
        .tools(&id, &auth.locale, Some(&user_code), workspace.as_deref())
        .await
    {
        Ok(tools) => success_json(SurfaceToolsResponse {
            tools: tools.into_iter().map(SurfaceToolResponse::from).collect(),
        }),
        Err(error) => surface_failure(error, &auth.locale),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InvokeSurfaceToolRequest {
    #[serde(default)]
    arguments: Value,
}

async fn invoke_tool(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path((id, tool_name)): Path<(String, String)>,
    Query(query): Query<SurfaceToolQuery>,
    body: Result<Json<InvokeSurfaceToolRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let workspace = match validated_surface_workspace(&state, query.workspace_code.as_deref()) {
        Ok(workspace) => workspace,
        Err(error) => return surface_failure(error, &auth.locale),
    };
    let request = match body {
        Ok(Json(request)) => request,
        Err(error) => {
            tracing::warn!(%error, "capability surface tool request body is invalid");
            return surface_failure(
                SurfaceApiError::InvalidRequest(SurfaceInvalidRequest::Body),
                &auth.locale,
            );
        }
    };
    let arguments = match request.arguments {
        Value::Null => Value::Object(serde_json::Map::new()),
        value @ Value::Object(_) => value,
        _ => {
            return surface_failure(
                SurfaceApiError::InvalidRequest(SurfaceInvalidRequest::Arguments),
                &auth.locale,
            );
        }
    };
    let service = surface_service(&state);
    let user_code = auth.user().user_code.clone();
    match service
        .invoke(
            &id,
            &tool_name,
            arguments,
            &auth.locale,
            Some(&user_code),
            workspace.as_deref(),
        )
        .await
    {
        Ok(execution) => success_json(SurfaceToolInvocationResponse::from(execution)),
        Err(error) => surface_failure(error, &auth.locale),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SurfaceBackendCallRequest {
    method: String,
    #[serde(default)]
    params: Value,
}

async fn backend_call(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Result<Json<SurfaceBackendCallRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let request = match body {
        Ok(Json(request)) => request,
        Err(error) => {
            tracing::warn!(%error, "capability surface backend-call request body is invalid");
            return surface_failure(
                SurfaceApiError::InvalidRequest(SurfaceInvalidRequest::Body),
                &auth.locale,
            );
        }
    };
    let service = surface_service(&state);
    match service
        .backend_call(&id, &request.method, request.params, &auth.locale)
        .await
    {
        Ok(result) => success_json(SurfaceBackendCallResponse(result)),
        Err(error) => surface_failure(error, &auth.locale),
    }
}

async fn get_permissions(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let service = surface_service(&state);
    match tokio::task::spawn_blocking(move || service.permissions(&id)).await {
        Ok(Ok(permissions)) => success_json(SurfacePermissionsResponse::from(permissions)),
        Ok(Err(error)) => surface_failure(error, &auth.locale),
        Err(error) => internal_failure(&auth.locale, error.to_string()),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateSurfacePermissionsRequest {
    grants: BTreeMap<String, bool>,
}

async fn update_permissions(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Result<Json<UpdateSurfacePermissionsRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let request = match body {
        Ok(Json(request)) => request,
        Err(error) => {
            tracing::warn!(%error, "capability surface permissions request body is invalid");
            return surface_failure(
                SurfaceApiError::InvalidRequest(SurfaceInvalidRequest::Body),
                &auth.locale,
            );
        }
    };
    let service = surface_service(&state);
    match tokio::task::spawn_blocking(move || service.update_permissions(&id, &request.grants))
        .await
    {
        Ok(Ok(permissions)) => success_json(SurfacePermissionsResponse::from(permissions)),
        Ok(Err(error)) => surface_failure(error, &auth.locale),
        Err(error) => internal_failure(&auth.locale, error.to_string()),
    }
}
