use crate::{
    app::AppState,
    application::{
        agent::{
            CapabilityPackInfo, PackConfigurationError, PackConfigurationSnapshot,
            installed_extension_implementations, query_installed_capability_packs,
            read_installed_pack_readme,
        },
        capability::{CAPABILITY_UNINSTALL_REFERENCED, CapabilityQueueOutcome},
    },
    response::ApiResponse,
};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde::Deserialize;

mod center;
mod queue;

pub fn routes() -> Router<AppState> {
    Router::new()
        .merge(center::routes())
        .merge(queue::routes())
        .route("/api/v1/capabilities/packs", get(list_capability_packs))
        .route(
            "/api/v1/capabilities/packs/{id}/readme",
            get(get_pack_readme),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/pages/{page}",
            get(get_page),
        )
        .route("/api/v1/capabilities/packs/{id}/pages", get(list_pages))
        .route("/api/v1/capabilities/packs/{id}", delete(uninstall_pack))
        .route(
            "/api/v1/capabilities/packs/import",
            post(import_pack).layer(DefaultBodyLimit::max(128 * 1024 * 1024)),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/enabled",
            put(set_pack_enabled),
        )
        .route(
            "/api/v1/capabilities/packs/{id}/configuration",
            get(get_pack_configuration)
                .put(update_pack_configuration)
                .delete(reset_pack_configuration)
                .layer(DefaultBodyLimit::max(256 * 1024)),
        )
        .route(
            "/api/v1/capabilities/extensions",
            get(list_extension_implementations),
        )
        .route(
            "/api/v1/capabilities/extensions/{point}/implementations/{implementation_id}/enabled",
            put(set_extension_implementation_enabled),
        )
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PackConfigurationVo {
    pack_id: String,
    configurable: bool,
    schema: Option<serde_json::Value>,
    value: serde_json::Value,
    default_value: serde_json::Value,
    configured_secret_paths: Vec<String>,
    effective: bool,
    last_error: Option<String>,
}

impl From<PackConfigurationSnapshot> for PackConfigurationVo {
    fn from(snapshot: PackConfigurationSnapshot) -> Self {
        Self {
            pack_id: snapshot.pack_id,
            configurable: snapshot.configurable,
            schema: snapshot.schema,
            value: snapshot.value,
            default_value: snapshot.default_value,
            configured_secret_paths: snapshot.configured_secret_paths,
            effective: snapshot.effective,
            last_error: snapshot.last_error,
        }
    }
}

type GetPackConfigurationVo = PackConfigurationVo;
type UpdatePackConfigurationVo = PackConfigurationVo;
type ResetPackConfigurationVo = PackConfigurationVo;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdatePackConfigurationRequest {
    value: serde_json::Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetExtensionImplementationEnabledRequest {
    enabled: bool,
}

async fn get_pack_configuration(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    match state
        .agent_framework
        .pack_configuration_snapshot(&id, &auth.locale)
    {
        Ok(snapshot) => {
            let vo: GetPackConfigurationVo = snapshot.into();
            Json(ApiResponse::protocol_success(vo)).into_response()
        }
        Err(error) => pack_configuration_failure(error, &auth.locale),
    }
}

async fn update_pack_configuration(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Result<Json<UpdatePackConfigurationRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let request = match request {
        Ok(Json(request)) => request,
        Err(_) => {
            return pack_configuration_failure(
                PackConfigurationError::Invalid("request body must contain a JSON value".into()),
                &auth.locale,
            );
        }
    };
    match state
        .agent_framework
        .update_pack_configuration(&id, request.value, &auth.locale)
        .await
    {
        Ok(snapshot) => {
            let vo: UpdatePackConfigurationVo = snapshot.into();
            Json(ApiResponse::protocol_success(vo)).into_response()
        }
        Err(error) => pack_configuration_failure(error, &auth.locale),
    }
}

async fn reset_pack_configuration(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    match state
        .agent_framework
        .reset_pack_configuration(&id, &auth.locale)
        .await
    {
        Ok(snapshot) => {
            let vo: ResetPackConfigurationVo = snapshot.into();
            Json(ApiResponse::protocol_success(vo)).into_response()
        }
        Err(error) => pack_configuration_failure(error, &auth.locale),
    }
}

fn pack_configuration_failure(error: PackConfigurationError, locale: &str) -> Response {
    use crate::application::capability::error;
    let (status, descriptor) = match &error {
        PackConfigurationError::NotFound => (StatusCode::NOT_FOUND, error::PACK_CONFIG_NOT_FOUND),
        PackConfigurationError::NotConfigurable => {
            (StatusCode::BAD_REQUEST, error::PACK_NOT_CONFIGURABLE)
        }
        PackConfigurationError::Invalid(_) => (StatusCode::BAD_REQUEST, error::PACK_CONFIG_INVALID),
        PackConfigurationError::SaveFailed(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            error::PACK_CONFIG_SAVE_FAILED,
        ),
    };
    let mut message = tron_i18n::translate(locale, descriptor.message_key).into_owned();
    match error {
        PackConfigurationError::Invalid(detail) | PackConfigurationError::SaveFailed(detail) => {
            message = format!("{message}: {detail}");
        }
        _ => {}
    }
    (
        status,
        Json(ApiResponse::protocol_error(descriptor.code, message)),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PackListQuery {
    #[serde(default = "include_contents_by_default")]
    include_contents: bool,
    id: Option<String>,
}
fn include_contents_by_default() -> bool {
    true
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackReadmeQuery {
    file: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PackReadmeVo {
    file: String,
    content: String,
}

async fn get_pack_readme(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<PackReadmeQuery>,
) -> Response {
    let file_name = query.file.trim().to_owned();
    let root = state.agent_framework.pack_root().to_path_buf();
    let lookup_file = file_name.clone();
    let result = tokio::task::spawn_blocking(move || {
        read_installed_pack_readme(&root, &id, &lookup_file)
    })
    .await;
    match result {
        Ok(Ok(Some(content))) => Json(ApiResponse::protocol_success(PackReadmeVo {
            file: file_name,
            content,
        }))
        .into_response(),
        Ok(Ok(None)) => (
            StatusCode::NOT_FOUND,
            Json(ApiResponse::protocol_error(
                "NOT_FOUND",
                "README file not found in installed pack",
            )),
        )
            .into_response(),
        Ok(Err(error)) => (
            StatusCode::BAD_REQUEST,
            Json(ApiResponse::protocol_error("INVALID_REQUEST", error)),
        )
            .into_response(),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiResponse::protocol_error(
                "INTERNAL_ERROR",
                "Failed to read installed pack README",
            )),
        )
            .into_response(),
    }
}

async fn list_capability_packs(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PackListQuery>,
) -> Response {
    let locale = crate::shared::locale::resolve_request_locale(
        headers
            .get(axum::http::header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    );
    let root = state.agent_framework.pack_root().to_path_buf();
    let records = tokio::task::spawn_blocking(move || {
        let records = query_installed_capability_packs(
            &root,
            &locale,
            query.include_contents,
            query.id.as_deref(),
        )?;
        // The active state of dependents must come from the whole installed
        // set, not only from a response filtered by pack id.
        let installed = query_installed_capability_packs(&root, &locale, false, None)?
            .into_iter()
            .map(|pack| pack.id)
            .collect::<Vec<_>>();
        Ok((records, installed))
    })
    .await;
    match records {
        Err(error) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CAPABILITY_LIST_FAILED",
            error.to_string(),
        ),
        Ok(result) => match result {
            Ok((mut records, installed)) => {
                let errors = state.agent_framework.pack_errors();
                let active = installed
                    .into_iter()
                    .map(|id| {
                        let enabled = state.agent_framework.is_pack_active(&id);
                        (id, enabled)
                    })
                    .collect();
                let unassigned = match state.agent_framework.unassigned_pack_skills() {
                    Ok(groups) => groups,
                    Err(error) => {
                        tracing::warn!(%error, "failed to aggregate unassigned pack skills");
                        std::collections::BTreeMap::new()
                    }
                };
                for pack in &mut records {
                    if pack.kind == "capability" {
                        pack.effective = state.agent_framework.is_pack_active(&pack.id);
                    }
                    pack.last_error = errors.get(&pack.id).cloned();
                    pack.unassigned_skill_count = if pack.effective {
                        unassigned.get(&pack.id).map_or(0, Vec::len)
                    } else {
                        0
                    };
                }
                // `dependents[].enabled` follows the host's active state of the
                // full installed set.
                CapabilityPackInfo::sync_dependent_enabled_with(&mut records, &active);
                Json(ApiResponse::success(records)).into_response()
            }
            Err(error) => failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "CAPABILITY_LIST_FAILED",
                error,
            ),
        },
    }
}

async fn list_extension_implementations(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Response {
    let locale = crate::shared::locale::resolve_request_locale(
        headers
            .get(axum::http::header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    );
    list_extension_implementations_for(state, &locale).await
}

async fn list_extension_implementations_for(state: AppState, locale: &str) -> Response {
    let packs = state.agent_framework.capability_packs();
    let implementations = state.agent_framework.implementation_state();
    let selected = state.agent_framework.selected_implementation_state();
    match installed_extension_implementations(
        state.agent_framework.pack_root(),
        &packs,
        &implementations,
        &selected,
        locale,
    ) {
        Ok(records) => Json(ApiResponse::success(records)).into_response(),
        Err(error) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CAPABILITY_LIST_FAILED",
            error,
        ),
    }
}

async fn set_extension_implementation_enabled(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path((point, implementation_id)): Path<(String, String)>,
    request: Result<
        Json<SetExtensionImplementationEnabledRequest>,
        axum::extract::rejection::JsonRejection,
    >,
) -> Response {
    let request = match request {
        Ok(Json(request)) => request,
        Err(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "CAPABILITY_INVALID_REQUEST",
                tron_i18n::translate(&auth.locale, "capabilities.invalid_request").into_owned(),
            );
        }
    };
    match state
        .agent_framework
        .set_extension_implementation_enabled(
            &point,
            &implementation_id,
            request.enabled,
            &auth.locale,
        )
        .await
    {
        Ok(records) => Json(ApiResponse::success(records)).into_response(),
        Err(error) => {
            use crate::application::agent::ImplementationToggleError;
            let (status, descriptor) = match &error {
                ImplementationToggleError::NotFound => (
                    StatusCode::NOT_FOUND,
                    crate::application::capability::error::EXTENSION_IMPL_NOT_FOUND,
                ),
                ImplementationToggleError::Required => (
                    StatusCode::CONFLICT,
                    crate::application::capability::error::EXTENSION_IMPL_REQUIRED,
                ),
                ImplementationToggleError::PackDisabled => (
                    StatusCode::CONFLICT,
                    crate::application::capability::error::EXTENSION_IMPL_PACK_DISABLED,
                ),
                ImplementationToggleError::Failed(_) => {
                    return failure(
                        StatusCode::CONFLICT,
                        "CAPABILITY_RECONFIGURE_FAILED",
                        error.to_string(),
                    );
                }
            };
            (
                status,
                Json(ApiResponse::protocol_error(
                    descriptor.code,
                    tron_i18n::translate(&auth.locale, descriptor.message_key).into_owned(),
                )),
            )
                .into_response()
        }
    }
}

/// Both the synchronous enable endpoint and the queued endpoint reject a
/// package that is neither built in nor installed. Keeping one check means the
/// queued path cannot enqueue a target that the direct path would refuse.
async fn ensure_pack_available(state: &AppState, id: &str, locale: &str) -> Result<(), Response> {
    if state.agent_framework.is_pack_installed(id) {
        return Ok(());
    }
    if crate::application::agent::capability_pack_catalog()
        .iter()
        .any(|pack| pack.id == id)
    {
        return Err(failure(
            StatusCode::NOT_FOUND,
            "CAPABILITY_PACK_NOT_FOUND",
            tron_i18n::t!("capabilities.pack_not_installed", locale = locale).into_owned(),
        ));
    }
    let root = state.agent_framework.pack_root().to_path_buf();
    let package = id.to_owned();
    let installed = crate::app::telemetry::spawn_blocking_traced(move || {
        eliteforge_agent_capability_runtime::CapabilityPackManager::new(root).and_then(|manager| {
            manager
                .installed()
                .map(|packs| packs.into_iter().any(|pack| pack.manifest.id == package))
        })
    });
    match installed.await {
        Ok(Ok(true)) => Ok(()),
        Ok(Ok(false)) => Err(failure(
            StatusCode::NOT_FOUND,
            "CAPABILITY_PACK_NOT_FOUND",
            tron_i18n::t!("capabilities.pack_not_installed", locale = locale).into_owned(),
        )),
        Ok(Err(error)) => Err(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CAPABILITY_LIST_FAILED",
            error.to_string(),
        )),
        Err(error) => Err(failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "CAPABILITY_LIST_FAILED",
            error.to_string(),
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EnabledRequest {
    enabled: bool,
    /// Disabling proceeds even though enabled installed packs still depend on
    /// this one.
    #[serde(default)]
    force: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ReferencedDependentVo {
    pack_id: String,
    name: String,
    enabled: bool,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PackReferencedVo {
    pack_id: String,
    /// Enabled installed packs whose manifest depends on the target.
    referenced_by: Vec<ReferencedDependentVo>,
    force_available: bool,
}

/// Shared guard for the direct uninstall and disable endpoints: an enabled
/// installed pack that still depends on the target blocks the change unless
/// the request is forced. Reuses the referenced code so the UI can offer the
/// force confirmation.
async fn referenced_dependents_response(
    state: &AppState,
    pack_id: &str,
    force: bool,
    locale: &str,
) -> Option<Response> {
    if force {
        return None;
    }
    let dependents = match crate::application::capability::center::enabled_dependents_of(
        &state.agent_framework,
        locale,
        pack_id,
    )
    .await
    {
        Ok(dependents) => dependents,
        Err(error) => {
            // Without the manifest catalog the check cannot decide; let the
            // runtime's own reference checks run instead of blocking.
            tracing::warn!(
                %error,
                pack = pack_id,
                "installed pack catalog unavailable; skipping dependent check"
            );
            return None;
        }
    };
    if dependents.is_empty() {
        return None;
    }
    let names = dependents
        .iter()
        .map(|(_, name)| name.clone())
        .collect::<Vec<_>>();
    Some(
        (
            StatusCode::CONFLICT,
            Json(ApiResponse {
                code: CAPABILITY_UNINSTALL_REFERENCED,
                message: tron_i18n::t!(
                    "capabilities.uninstall_dependency_referenced",
                    locale = locale,
                    names = names.join(", ")
                ),
                data: PackReferencedVo {
                    pack_id: pack_id.to_owned(),
                    referenced_by: dependents
                        .into_iter()
                        .map(|(pack_id, name)| ReferencedDependentVo {
                            pack_id,
                            name,
                            enabled: true,
                        })
                        .collect(),
                    force_available: true,
                },
            }),
        )
            .into_response(),
    )
}

async fn set_pack_enabled(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<EnabledRequest>,
) -> Response {
    let locale = crate::shared::locale::resolve_request_locale(
        headers
            .get(axum::http::header::ACCEPT_LANGUAGE)
            .and_then(|value| value.to_str().ok()),
    );
    if let Err(response) = ensure_pack_available(&state, &id, &locale).await {
        return response;
    }
    if !request.enabled && !state.agent_framework.pack_can_disable(&id) {
        return failure(
            StatusCode::FORBIDDEN,
            "CAPABILITY_SYSTEM_REQUIRED",
            "System capability packs cannot be disabled".into(),
        );
    }
    if !request.enabled
        && let Some(response) =
            referenced_dependents_response(&state, &id, request.force, &locale).await
    {
        return response;
    }
    match state
        .agent_framework
        .set_pack_enabled(&id, request.enabled, &locale)
        .await
    {
        Ok(()) => {
            list_capability_packs(
                State(state),
                headers,
                Query(PackListQuery {
                    include_contents: false,
                    id: None,
                }),
            )
            .await
        }
        Err(error) => failure(StatusCode::CONFLICT, "CAPABILITY_RECONFIGURE_FAILED", error),
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportPackVo {
    pack_id: String,
    version: String,
    enabled: bool,
    item_id: String,
    status: &'static str,
    error: Option<String>,
}

async fn import_pack(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> Response {
    let mut bytes = None;
    loop {
        match multipart.next_field().await {
            Ok(Some(field)) if field.name() == Some("file") => match field.bytes().await {
                Ok(value) if value.len() <= 128 * 1024 * 1024 => {
                    bytes = Some(value);
                    break;
                }
                Ok(_) => {
                    return failure(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "CAPABILITY_PACKAGE_TOO_LARGE",
                        tron_i18n::t!("capabilities.package_too_large", locale = &auth.locale)
                            .into_owned(),
                    );
                }
                Err(error) => {
                    return failure(
                        StatusCode::BAD_REQUEST,
                        "CAPABILITY_UPLOAD_FAILED",
                        error.to_string(),
                    );
                }
            },
            Ok(Some(_)) => continue,
            Ok(None) => break,
            Err(error) => {
                return failure(
                    StatusCode::BAD_REQUEST,
                    "CAPABILITY_UPLOAD_FAILED",
                    error.to_string(),
                );
            }
        }
    }
    let Some(bytes) = bytes else {
        return failure(
            StatusCode::BAD_REQUEST,
            "CAPABILITY_FILE_REQUIRED",
            tron_i18n::t!("capabilities.file_required", locale = &auth.locale).into_owned(),
        );
    };
    let enqueued = match state
        .agent_framework
        .enqueue_local_import(bytes.to_vec(), &auth.locale)
        .await
    {
        Ok(result) => result,
        Err(crate::application::agent::LocalImportEnqueueError::Rejected(error)) => {
            return failure(StatusCode::CONFLICT, "CAPABILITY_IMPORT_REJECTED", error);
        }
        Err(crate::application::agent::LocalImportEnqueueError::Full) => {
            return failure(
                StatusCode::CONFLICT,
                "CAPABILITY_QUEUE_FULL",
                tron_i18n::t!("capabilities.queue.full", locale = &auth.locale).into_owned(),
            );
        }
        Err(crate::application::agent::LocalImportEnqueueError::Unavailable(error)) => {
            tracing::warn!(%error, "local capability import queue enqueue failed");
            return failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "CAPABILITY_QUEUE_UNAVAILABLE",
                tron_i18n::t!("capabilities.queue.unavailable", locale = &auth.locale).into_owned(),
            );
        }
    };
    // Mirror the direct queue endpoint: an empty queue with idle Agents is
    // drained immediately so a local ZIP import reports its real outcome
    // instead of always answering "pending".
    if enqueued.was_empty && state.agent_framework.external_idle() {
        if let Err(error) = state.agent_framework.process_capability_queue(1).await {
            tracing::warn!(%error, "local capability import immediate pass failed");
        }
    }
    let (status, error) = match state.agent_framework.capability_queue_outcome(&enqueued.item.id) {
        Ok(CapabilityQueueOutcome::Succeeded) => ("succeeded", None),
        Ok(CapabilityQueueOutcome::Failed { error, .. }) => ("failed", Some(error)),
        Ok(CapabilityQueueOutcome::Pending) => ("pending", None),
        Err(error) => {
            tracing::warn!(%error, "local capability import outcome lookup failed");
            ("pending", None)
        }
    };
    let enabled =
        status == "succeeded" && state.agent_framework.is_pack_active(&enqueued.item.pack_id);
    Json(ApiResponse::protocol_success(ImportPackVo {
        pack_id: enqueued.item.pack_id,
        version: enqueued.version,
        enabled,
        item_id: enqueued.item.id,
        status,
        error,
    }))
    .into_response()
}
fn failure(status: StatusCode, code: &'static str, message: String) -> Response {
    (status, Json(ApiResponse::error(code, message))).into_response()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UninstallPackVo {
    id: String,
    uninstalled: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UninstallPackQuery {
    #[serde(default)]
    force: bool,
}

async fn uninstall_pack(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<UninstallPackQuery>,
) -> Response {
    if !state.agent_framework.pack_can_uninstall(&id) {
        return failure(
            StatusCode::FORBIDDEN,
            "CAPABILITY_BUILTIN_IMMUTABLE",
            "Built-in and system capability packs cannot be uninstalled".into(),
        );
    }
    if let Some(response) =
        referenced_dependents_response(&state, &id, query.force, &auth.locale).await
    {
        return response;
    }
    match state.agent_framework.uninstall_pack(&id, query.force).await {
        Ok(()) => Json(ApiResponse::protocol_success(UninstallPackVo {
            id,
            uninstalled: true,
        }))
        .into_response(),
        Err(error) => {
            let (code, message_key) = if error.contains("referenced by a durable run") {
                // Resumable runs can be abandoned on explicit request; the UI
                // confirms once more before repeating the delete with `force`.
                ("101031002", "capabilities.uninstall_referenced")
            } else if error.contains("Busy") || error.contains("busy") || error.contains("active") {
                ("101031004", "capabilities.uninstall_busy")
            } else {
                ("101031003", "capabilities.uninstall_incomplete")
            };
            (
                StatusCode::CONFLICT,
                Json(ApiResponse::protocol_error(
                    code,
                    format!(
                        "{}: {error}",
                        tron_i18n::t!(message_key, locale = &auth.locale)
                    ),
                )),
            )
                .into_response()
        }
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct GetPageVo {
    pack_id: String,
    version: String,
    digest: String,
    page_id: String,
    title: std::collections::BTreeMap<String, String>,
    entry: String,
    assets: std::collections::BTreeMap<String, String>,
}
async fn get_page(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path((id, page)): Path<(String, String)>,
) -> Response {
    let host = state.agent_framework.clone();
    match tokio::task::spawn_blocking(move || host.capability_page(&id, &page)).await {
        Ok(Ok(p)) => (
            [(axum::http::header::CACHE_CONTROL, "no-store")],
            Json(ApiResponse::protocol_success(GetPageVo {
                pack_id: p.pack_id,
                version: p.version,
                digest: p.digest,
                page_id: p.page_id,
                title: p.title,
                entry: p.entry,
                assets: p.assets,
            })),
        )
            .into_response(),
        _ => failure(
            StatusCode::NOT_FOUND,
            "CAPABILITY_PAGE_UNAVAILABLE",
            tron_i18n::t!("capabilities.page_unavailable", locale = &auth.locale).into_owned(),
        ),
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ListPagesVo {
    id: String,
    title: std::collections::BTreeMap<String, String>,
}
async fn list_pages(
    auth: crate::adapters::inbound::http::auth::RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Response {
    let host = state.agent_framework.clone();
    match tokio::task::spawn_blocking(move || host.capability_page_catalog(&id)).await {
        Ok(Ok(pages)) => (
            [(axum::http::header::CACHE_CONTROL, "no-store")],
            Json(ApiResponse::protocol_success(
                pages
                    .into_iter()
                    .map(|p| ListPagesVo {
                        id: p.id,
                        title: p.title,
                    })
                    .collect::<Vec<_>>(),
            )),
        )
            .into_response(),
        _ => failure(
            StatusCode::NOT_FOUND,
            "CAPABILITY_PAGE_UNAVAILABLE",
            tron_i18n::t!("capabilities.page_unavailable", locale = &auth.locale).into_owned(),
        ),
    }
}
