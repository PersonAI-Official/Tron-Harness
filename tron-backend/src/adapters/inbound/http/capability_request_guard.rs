//! Server-side enforcement for capability-originated host requests (R2-P0-1).
//!
//! The capability UI bridge attaches `X-Tron-Capability-Pack: <packId>` to
//! every request it makes. This middleware — mounted globally on the assembled
//! router, so it covers every `/api/v1/*` and `/mcp/*` route on both the local
//! and remote listeners — turns that identity into an authoritative permission
//! check:
//!
//! 1. for a request carrying `X-Tron-Capability-Pack`, and for every `PUT`
//!    request (so the host-only permissions update route still receives strict
//!    path validation), the path must pass strict normalization (encoded
//!    slashes, traversal segments, `//`, backslashes and control characters
//!    are denied); host requests without the pack header using other methods
//!    are passed through untouched;
//! 2. a request carrying `X-Tron-Capability-Pack` must not also carry the
//!    host-reserved `X-Assistant-Code` or `X-Tron-Host-Operation` headers;
//! 3. the pack must be active;
//! 4. `PUT /api/v1/capabilities/packs/{id}/permissions` additionally requires
//!    the host-only `X-Tron-Host-Operation: capability-permissions` header so a
//!    capability pack can never silently grant itself permissions;
//! 5. the `(method, pathname)` pair is classified through the ordered
//!    `ROUTE_RULES` table (`application::capability::route_permissions`);
//! 6. a `Required` permission must be declared by the pack's
//!    `tron/surfaces.json` and, for `host.*` permissions, explicitly granted
//!    by the user; a `SelfEnforced` route must belong to the calling pack
//!    itself.
//!
//! Requests without the capability pack header and without `PUT` (normal host
//! UI calls) are passed through unchanged before any path or permission
//! check. `PUT` requests still undergo strict normalization and, for the
//! permissions route, the host-only operation check. `/api/v1/health` and
//! `/api/v1/readiness` (and non-API static routes) are exempt.
use axum::{
    Json,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tron_i18n::t;

use crate::{
    adapters::inbound::http::auth::RequestAuthContext,
    app::AppState,
    application::capability::route_permissions::{
        ASSISTANT_CODE_HEADER, CAPABILITY_PACK_HEADER, CAPABILITY_PERMISSION_REQUIRED_CODE,
        CapabilityRouteDecision, HOST_OPERATION_CAPABILITY_PERMISSIONS, HOST_OPERATION_HEADER,
        capability_path_pack_id, classify_normalized_capability_route, is_capability_guard_scope,
        is_guard_exempt_path, normalize_capability_path, requires_host_operation,
    },
    response::ApiResponse,
};

fn request_locale(request: &Request) -> String {
    if let Some(auth) = request.extensions().get::<RequestAuthContext>() {
        return auth.locale.clone();
    }
    crate::shared::locale::resolve_request_locale(
        request
            .headers()
            .get(header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    )
}

fn permission_error(message: String) -> Response {
    (
        StatusCode::FORBIDDEN,
        Json(ApiResponse::<crate::response::EmptyData>::protocol_error(
            CAPABILITY_PERMISSION_REQUIRED_CODE,
            message,
        )),
    )
        .into_response()
}

fn pack_invalid(locale: &str) -> Response {
    permission_error(t!("capability_guard.pack_invalid", locale = locale).into_owned())
}

fn pack_inactive(locale: &str) -> Response {
    permission_error(t!("capability_guard.pack_inactive", locale = locale).into_owned())
}

fn permission_required(locale: &str, permission: &str) -> Response {
    // Interpolated `t!` already returns an owned `String`.
    permission_error(t!(
        "capability_guard.permission_required",
        locale = locale,
        permission = permission
    ))
}

fn permission_unverified(locale: &str) -> Response {
    permission_error(t!("capability_guard.permission_unverified", locale = locale).into_owned())
}

fn route_denied(locale: &str) -> Response {
    permission_error(t!("capability_guard.route_denied", locale = locale).into_owned())
}

fn host_operation_required(locale: &str) -> Response {
    permission_error(t!("capability_guard.host_operation_required", locale = locale).into_owned())
}

fn reserved_header_forbidden(locale: &str) -> Response {
    permission_error(
        t!(
            "capability_guard.reserved_header_forbidden",
            locale = locale
        )
        .into_owned(),
    )
}

/// Axum route-layer middleware enforcing the capability permission contract.
///
/// Mounted as a global layer on the assembled router (both local and remote
/// builds), so it also covers the routes that live outside
/// `build_protected_routes` (remote access, profiles, MCP transport, ...).
pub async fn require_capability_permission(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let method = request.method().as_str().to_owned();
    let raw_path = request.uri().path().to_owned();
    let locale = request_locale(&request);

    // Non-API static routes (frontend assets, SPA fallback) are not guarded.
    if !is_capability_guard_scope(&raw_path) {
        return next.run(request).await;
    }

    // Strict normalization is shared with the classifier. It is only required
    // for pack-originated requests and for PUT (which includes the host-only
    // permissions route); a normal host request with an encoded slash in a
    // path parameter must reach its handler untouched.
    let has_pack_header = request.headers().contains_key(CAPABILITY_PACK_HEADER);
    let is_put = method.eq_ignore_ascii_case("PUT");
    if !has_pack_header && !is_put {
        return next.run(request).await;
    }

    // A malformed path is denied outright rather than handed to any handler.
    let Some(path) = normalize_capability_path(&raw_path) else {
        return route_denied(&locale);
    };

    // Health/readiness are publicly reachable and never permission-gated.
    if is_guard_exempt_path(&path) {
        return next.run(request).await;
    }

    // Host-only operations must carry the explicit host-operation proof. This
    // is checked regardless of whether a capability pack header is present, so
    // neither a forged bridge call nor a plain capability-authenticated request
    // can update grants.
    if requires_host_operation(&method, &path) {
        let host_operation = request
            .headers()
            .get(HOST_OPERATION_HEADER)
            .and_then(|value| value.to_str().ok())
            .map(str::trim);
        if host_operation != Some(HOST_OPERATION_CAPABILITY_PERMISSIONS) {
            return host_operation_required(&locale);
        }
    }

    let Some(pack_header) = request.headers().get(CAPABILITY_PACK_HEADER) else {
        // Host UI request: existing behaviour is unchanged.
        return next.run(request).await;
    };
    let Some(pack_id) = pack_header
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
    else {
        return pack_invalid(&locale);
    };

    // R2-P0-3 defense in depth: a pack-originated request must never carry
    // host-reserved identity or host-operation headers. The bridge strips them
    // from plugin-supplied headers; a raw fetch that smuggles them is rejected.
    if request.headers().contains_key(ASSISTANT_CODE_HEADER)
        || request.headers().contains_key(HOST_OPERATION_HEADER)
    {
        return reserved_header_forbidden(&locale);
    }

    if !state.agent_framework.is_pack_active(&pack_id) {
        return pack_inactive(&locale);
    }

    match classify_normalized_capability_route(&method, &path) {
        // Only the four own-pack capability subresources (tools, tools invoke,
        // backend-call, events) are self-enforced by their handlers. The guard
        // still applies the own-pack boundary so a raw fetch cannot reach
        // another pack's tools or event stream.
        CapabilityRouteDecision::SelfEnforced => {
            if capability_path_pack_id(&path) != Some(pack_id.as_str()) {
                return route_denied(&locale);
            }
            next.run(request).await
        }
        CapabilityRouteDecision::Denied => route_denied(&locale),
        CapabilityRouteDecision::Required(permission) => {
            let declaration = match state.agent_framework.surface_declaration(&pack_id) {
                Ok(Some(declaration)) => declaration,
                Ok(None) => return pack_inactive(&locale),
                Err(error) => {
                    tracing::warn!(
                        pack_id = %pack_id,
                        %error,
                        "capability permission guard could not read the pack surface declaration"
                    );
                    return permission_unverified(&locale);
                }
            };
            if !declaration
                .permissions
                .iter()
                .any(|declared| declared == permission)
            {
                return permission_required(&locale, permission);
            }
            // `agent.read`, `tools.call` and `backend.call` are manifest
            // declarations; only `host.*` permissions are user-grantable.
            if permission.starts_with("host.") {
                match state.surface_grants.is_granted(&pack_id, permission) {
                    Ok(true) => {}
                    Ok(false) => return permission_required(&locale, permission),
                    Err(error) => {
                        tracing::warn!(
                            pack_id = %pack_id,
                            %permission,
                            %error,
                            "capability permission guard could not read host permission grants"
                        );
                        return permission_unverified(&locale);
                    }
                }
            }
            next.run(request).await
        }
    }
}
