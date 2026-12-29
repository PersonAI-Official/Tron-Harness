mod transport;

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use crate::{
    adapters::inbound::http::auth::RequestAuthContext,
    application::mcp::{McpOAuthDiscoverySummary, McpOAuthStatusView, McpService},
    domain::mcp::{
        McpAuthReadiness, McpServerAuthKind, PlatformMcpServerListQuery,
        PlatformMcpServerRecord, WorkspaceMcpServerListQuery,
    },
    response::ApiResponse,
};

use super::{
    error_mapper::mcp_error_response,
    request::{
        CreatePlatformMcpServerRequest, UpdatePlatformMcpGatewayRequest,
        UpdatePlatformMcpServerRequest, VerifyPlatformMcpServerDraftRequest,
        VerifyPlatformMcpServerRequest, McpOAuthAuthorizeRequest, McpOAuthDisconnectRequest,
    },
    response::{
        McpOAuthAuthorizeResponse, McpOAuthDisconnectResponse, McpOAuthStatusResponse,
    },
};

pub use transport::variables_transport;

pub async fn get_gateway(State(mcp): State<McpService>) -> Response {
    match mcp.get_gateway_config() {
        Ok(config) => Json(ApiResponse::success(config)).into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn patch_gateway(
    State(mcp): State<McpService>,
    Json(request): Json<UpdatePlatformMcpGatewayRequest>,
) -> Response {
    match mcp.update_gateway_config(request.into()) {
        Ok(config) => Json(ApiResponse::success(config)).into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn list_platform_servers(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Query(query): Query<PlatformMcpServerListQuery>,
) -> Response {
    match mcp.list_platform_servers(query) {
        Ok(records) => {
            let statuses = mcp
                .mcp_oauth_status_map(&auth.user().user_code, &records)
                .await;
            let mut items = Vec::with_capacity(records.len());
            for server in records {
                let oauth_status = statuses.get(&server.server_code).cloned();
                items.push(server_assignment_vo(&mcp, &auth, server, oauth_status).await);
            }
            Json(ApiResponse::protocol_success(items)).into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn get_platform_server(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
) -> Response {
    match mcp.get_platform_server(&server_code) {
        Ok(record) => {
            let oauth_status = server_oauth_status(&mcp, &auth, &record).await;
            Json(ApiResponse::success(
                server_assignment_vo(&mcp, &auth, record, oauth_status).await,
            ))
            .into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn create_platform_server(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Json(request): Json<CreatePlatformMcpServerRequest>,
) -> Response {
    match mcp.create_platform_server(request.into()) {
        Ok(record) => {
            mcp.schedule_auto_health_check(
                &record.server_code,
                Some(&auth.user().user_code),
                &auth.locale,
            );
            let oauth_status = server_oauth_status(&mcp, &auth, &record).await;
            (
                StatusCode::CREATED,
                Json(ApiResponse::success(
                    server_assignment_vo(&mcp, &auth, record, oauth_status).await,
                )),
            )
                .into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn verify_platform_server_draft(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Json(request): Json<VerifyPlatformMcpServerDraftRequest>,
) -> Response {
    match mcp
        .verify_platform_server_draft(
            request.into(),
            Some(&auth.user().user_code),
            &auth.locale,
        )
        .await
    {
        Ok(record) => Json(ApiResponse::success(McpServerRecordResponse {
            oauth_discovery: mcp.mcp_oauth_discovery_summary(&record),
            server: record,
        }))
        .into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn patch_platform_server(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
    Json(request): Json<UpdatePlatformMcpServerRequest>,
) -> Response {
    match mcp.update_platform_server(&server_code, request.into()) {
        Ok(record) => {
            mcp.schedule_auto_health_check(
                &record.server_code,
                Some(&auth.user().user_code),
                &auth.locale,
            );
            let oauth_status = server_oauth_status(&mcp, &auth, &record).await;
            Json(ApiResponse::success(
                server_assignment_vo(&mcp, &auth, record, oauth_status).await,
            ))
            .into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn verify_platform_server(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
    Json(request): Json<VerifyPlatformMcpServerRequest>,
) -> Response {
    match mcp
        .verify_platform_server(
            &server_code,
            request.into(),
            Some(&auth.user().user_code),
            &auth.locale,
        )
        .await
    {
        Ok(record) => {
            let oauth_status = server_oauth_status(&mcp, &auth, &record).await;
            Json(ApiResponse::success(
                server_assignment_vo(&mcp, &auth, record, oauth_status).await,
            ))
            .into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn enable_platform_server(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
) -> Response {
    match mcp.enable_platform_server(&server_code) {
        Ok(record) => {
            mcp.schedule_auto_health_check(
                &record.server_code,
                Some(&auth.user().user_code),
                &auth.locale,
            );
            let oauth_status = server_oauth_status(&mcp, &auth, &record).await;
            Json(ApiResponse::success(
                server_assignment_vo(&mcp, &auth, record, oauth_status).await,
            ))
            .into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn disable_platform_server(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
) -> Response {
    match mcp.disable_platform_server(&server_code) {
        Ok(record) => {
            let oauth_status = server_oauth_status(&mcp, &auth, &record).await;
            Json(ApiResponse::success(
                server_assignment_vo(&mcp, &auth, record, oauth_status).await,
            ))
            .into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn refresh_platform_server_health(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
) -> Response {
    match mcp
        .refresh_platform_server_health(
            &server_code,
            Some(&auth.user().user_code),
            &auth.locale,
        )
        .await
    {
        Ok(record) => {
            let oauth_status = server_oauth_status(&mcp, &auth, &record).await;
            Json(ApiResponse::success(
                server_assignment_vo(&mcp, &auth, record, oauth_status).await,
            ))
            .into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn delete_platform_server(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
) -> Response {
    match mcp.delete_platform_server(&server_code) {
        Ok(result) => {
            if result.deleted {
                mcp.disconnect_mcp_oauth_accounts_best_effort(
                    &auth.user().user_code,
                    &result.server_code,
                )
                .await;
            }
            Json(ApiResponse::success(result)).into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

pub async fn list_workspace_effective_servers(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(mcp): State<McpService>,
    Path(workspace_code): Path<String>,
    Query(query): Query<WorkspaceMcpServerListQuery>,
) -> Response {
    match mcp.list_workspace_effective_servers(&workspace_code, query) {
        Ok(records) => Json(ApiResponse::protocol_success(
            records
                .into_iter()
                .map(|server| {
                    let owner = mcp.capability_resource(&server.server_code);
                    WorkspaceMcpAssignmentVo {
                        provider_pack_id: owner.as_ref().map(|o| o.pack_id.clone()),
                        assignable: server.effective_enabled,
                        disabled_reason: owner.filter(|o| !o.available).map(|o| {
                            tron_i18n::t!(
                                "tron.mcp.capability_pack_disabled",
                                locale = &auth.locale,
                                pack = o.pack_id
                            )
                        }),
                        server,
                    }
                })
                .collect::<Vec<_>>(),
        ))
        .into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn enable_workspace_server(
    State(mcp): State<McpService>,
    Path((workspace_code, server_code)): Path<(String, String)>,
) -> Response {
    match mcp.enable_workspace_server(&workspace_code, &server_code) {
        Ok(record) => Json(ApiResponse::success(record)).into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn disable_workspace_server(
    State(mcp): State<McpService>,
    Path((workspace_code, server_code)): Path<(String, String)>,
) -> Response {
    match mcp.disable_workspace_server(&workspace_code, &server_code) {
        Ok(record) => Json(ApiResponse::success(record)).into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn authorize_mcp_oauth(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
    Json(request): Json<McpOAuthAuthorizeRequest>,
) -> Response {
    match mcp
        .authorize_mcp_oauth(
            &auth.user().user_code,
            &server_code,
            request.scopes,
            request.reset_discovery,
        )
        .await
    {
        Ok(view) => (
            StatusCode::CREATED,
            Json(ApiResponse::success(McpOAuthAuthorizeResponse::from(view))),
        )
            .into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn mcp_oauth_status(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
) -> Response {
    match mcp
        .mcp_oauth_status(&auth.user().user_code, &server_code)
        .await
    {
        Ok(view) => Json(ApiResponse::success(McpOAuthStatusResponse::from(view))).into_response(),
        Err(error) => mcp_error_response(error),
    }
}

pub async fn disconnect_mcp_oauth(
    auth: RequestAuthContext,
    State(mcp): State<McpService>,
    Path(server_code): Path<String>,
    Json(request): Json<McpOAuthDisconnectRequest>,
) -> Response {
    match mcp
        .disconnect_mcp_oauth(&auth.user().user_code, &server_code, request.force)
        .await
    {
        Ok(view) => {
            Json(ApiResponse::success(McpOAuthDisconnectResponse::from(view))).into_response()
        }
        Err(error) => mcp_error_response(error),
    }
}

async fn server_oauth_status(
    mcp: &McpService,
    auth: &RequestAuthContext,
    server: &PlatformMcpServerRecord,
) -> Option<McpOAuthStatusView> {
    if server.auth_kind != McpServerAuthKind::McpOAuth {
        return None;
    }
    mcp.mcp_oauth_status(&auth.user().user_code, &server.server_code)
        .await
        .ok()
}

async fn server_assignment_vo(
    mcp: &McpService,
    auth: &RequestAuthContext,
    server: PlatformMcpServerRecord,
    oauth_status: Option<McpOAuthStatusView>,
) -> PlatformMcpAssignmentVo {
    let owner = mcp.capability_resource(&server.server_code);
    let oauth_discovery = mcp.mcp_oauth_discovery_summary(&server);
    let oauth_authorized = oauth_status
        .as_ref()
        .is_some_and(|status| status.authorized);
    let auth_readiness = mcp
        .evaluate_auth_readiness(&server, Some(&auth.user().user_code), None, &auth.locale)
        .await;
    PlatformMcpAssignmentVo {
        provider_pack_id: owner.as_ref().map(|o| o.pack_id.clone()),
        assignable: server.enabled,
        disabled_reason: owner.filter(|o| !o.available).map(|o| {
            tron_i18n::t!(
                "tron.mcp.capability_pack_disabled",
                locale = &auth.locale,
                pack = o.pack_id
            )
        }),
        oauth_status,
        oauth_authorized,
        oauth_discovery,
        auth_readiness,
        server,
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PlatformMcpAssignmentVo {
    #[serde(flatten)]
    server: crate::domain::mcp::PlatformMcpServerRecord,
    provider_pack_id: Option<String>,
    assignable: bool,
    disabled_reason: Option<String>,
    oauth_status: Option<McpOAuthStatusView>,
    oauth_authorized: bool,
    /// Non-sensitive summary of persisted MCP OAuth discovery; the provider
    /// spec / client secret envelope in `authPayload.oauth` is never serialized.
    oauth_discovery: Option<McpOAuthDiscoverySummary>,
    /// Local, side-effect-free auth readiness (Contract A).
    auth_readiness: McpAuthReadiness,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct McpServerRecordResponse {
    #[serde(flatten)]
    server: PlatformMcpServerRecord,
    oauth_discovery: Option<McpOAuthDiscoverySummary>,
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WorkspaceMcpAssignmentVo {
    #[serde(flatten)]
    server: crate::domain::mcp::WorkspaceEffectiveMcpServerRecord,
    provider_pack_id: Option<String>,
    assignable: bool,
    disabled_reason: Option<String>,
}
