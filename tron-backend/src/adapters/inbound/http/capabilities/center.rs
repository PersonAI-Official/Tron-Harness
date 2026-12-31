use super::super::auth::RequestAuthContext;
use crate::{
    app::AppState,
    application::{
        agent::CapabilityQueueEnqueueError,
        capability::{
            center::{self, CenterPack, CenterQuery, CenterStatus},
            error::CapabilityCenterError,
            github_registry::{GithubRepoInspection, is_hex_sha256},
        },
        system_config::{SystemConfigChange, SystemConfigError},
    },
    config::{
        DEFAULT_CAPABILITY_REGISTRY_URL, MAX_CAPABILITY_INDEX_TTL_SECONDS,
        MIN_CAPABILITY_INDEX_TTL_SECONDS, validate_mirror_base_url, validate_registry_url,
    },
    response::{ApiResponse, EmptyData},
};
use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/capabilities/center", get(page))
        .route("/api/v1/capabilities/center/categories", get(categories))
        .route("/api/v1/capabilities/center/refresh", post(refresh))
        .route(
            "/api/v1/capabilities/center/settings",
            get(get_settings).put(update_settings),
        )
        .route(
            "/api/v1/capabilities/center/github/inspect",
            post(inspect_github),
        )
        .route("/api/v1/capabilities/center/releases/{id}", get(detail))
        .route(
            "/api/v1/capabilities/center/releases/{id}/readme",
            get(release_readme),
        )
        .route(
            "/api/v1/capabilities/center/releases/{id}/install",
            post(install),
        )
        .route("/api/v1/capabilities/center/updates", post(install_batch))
        .route(
            "/api/v1/capabilities/center/packs/{id}/versions",
            get(versions),
        )
}

struct CapabilityCenterApiError(CapabilityCenterError, String);

impl IntoResponse for CapabilityCenterApiError {
    fn into_response(self) -> Response {
        let status = self.0.status_code();
        let code = self.0.error_code();
        let message = self.0.localized_message(&self.1);
        (
            status,
            Json(ApiResponse::<EmptyData>::protocol_error(code, message)),
        )
            .into_response()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PageRequest {
    #[serde(default = "one")]
    current: u64,
    #[serde(default = "twenty")]
    size: u64,
    keyword: Option<String>,
    category: Option<String>,
    source: Option<String>,
    #[serde(default)]
    status: CenterStatus,
}
fn one() -> u64 {
    1
}
fn twenty() -> u64 {
    20
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageResponse {
    current: u64,
    size: u64,
    total: u64,
    records: Vec<CenterPack>,
    update_check_incomplete: bool,
}

async fn page(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    query: Result<Query<PageRequest>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<ApiResponse<PageResponse>>, CapabilityCenterApiError> {
    let Query(q) = query.map_err(|_| invalid_request(&auth.locale))?;
    let (records, total, update_check_incomplete) = center::page(
        &state.capability_registry,
        &state.agent_framework,
        &auth.locale,
        CenterQuery {
            current: q.current,
            size: q.size,
            keyword: q.keyword,
            category: q.category,
            source: q.source,
            status: q.status,
        },
    )
    .await
    .map_err(|e| CapabilityCenterApiError(e, auth.locale))?;
    Ok(Json(ApiResponse::protocol_success(PageResponse {
        current: q.current,
        size: q.size,
        total,
        records,
        update_check_incomplete,
    })))
}

#[derive(Serialize)]
struct CategoriesResponse {
    categories: Vec<String>,
}

async fn categories(
    auth: RequestAuthContext,
    State(state): State<AppState>,
) -> Result<Json<ApiResponse<CategoriesResponse>>, CapabilityCenterApiError> {
    let categories = center::categories(&state.capability_registry)
        .await
        .map_err(|e| CapabilityCenterApiError(e, auth.locale))?;
    Ok(Json(ApiResponse::protocol_success(CategoriesResponse {
        categories,
    })))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshResponse {
    generated_at: Option<String>,
    pack_count: usize,
    stale: bool,
}

async fn refresh(
    auth: RequestAuthContext,
    State(state): State<AppState>,
) -> Result<Json<ApiResponse<RefreshResponse>>, CapabilityCenterApiError> {
    let outcome = state
        .capability_registry
        .get_index(true)
        .await
        .map_err(|e| CapabilityCenterApiError(e, auth.locale))?;
    Ok(Json(ApiResponse::protocol_success(RefreshResponse {
        generated_at: outcome.index.generated_at.clone(),
        pack_count: outcome.index.packs.len(),
        stale: outcome.stale,
    })))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CenterSettingsResponse {
    revision: String,
    registry_url: String,
    mirror_base_url: String,
    index_ttl_seconds: u64,
    default_registry_url: &'static str,
    registry_url_overridden_by_env: bool,
    mirror_base_url_overridden_by_env: bool,
}

async fn get_settings(
    auth: RequestAuthContext,
    State(state): State<AppState>,
) -> Result<Json<ApiResponse<CenterSettingsResponse>>, CapabilityCenterApiError> {
    let doc = state
        .system_config
        .get()
        .map_err(|_| CapabilityCenterApiError(CapabilityCenterError::StorageFailed, auth.locale.clone()))?;
    let current = state.capability_registry.config_snapshot();
    let registry_item = doc
        .items
        .iter()
        .find(|item| item.path == "capabilityCenter.registryUrl");
    let mirror_item = doc
        .items
        .iter()
        .find(|item| item.path == "capabilityCenter.mirrorBaseUrl");
    let ttl_item = doc
        .items
        .iter()
        .find(|item| item.path == "capabilityCenter.indexTtlSeconds");

    let registry_url = registry_item
        .and_then(|item| item.value.as_ref())
        .and_then(|value| value.as_str())
        .map(str::to_owned)
        .unwrap_or(current.registry_url);
    let mirror_base_url = mirror_item
        .and_then(|item| item.value.as_ref())
        .and_then(|value| value.as_str())
        .map(str::to_owned)
        .unwrap_or(current.mirror_base_url);
    let index_ttl_seconds = ttl_item
        .and_then(|item| item.value.as_ref())
        .and_then(|value| value.as_u64())
        .unwrap_or(current.index_ttl_seconds);

    Ok(Json(ApiResponse::protocol_success(CenterSettingsResponse {
        revision: doc.revision,
        registry_url,
        mirror_base_url,
        index_ttl_seconds,
        default_registry_url: DEFAULT_CAPABILITY_REGISTRY_URL,
        registry_url_overridden_by_env: registry_item
            .is_some_and(|item| item.overridden_by_environment),
        mirror_base_url_overridden_by_env: mirror_item
            .is_some_and(|item| item.overridden_by_environment),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateCenterSettingsRequest {
    revision: Option<String>,
    registry_url: String,
    mirror_base_url: String,
    index_ttl_seconds: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCenterSettingsResponse {
    revision: String,
    registry_url: String,
    mirror_base_url: String,
    index_ttl_seconds: u64,
}

async fn update_settings(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    request: Result<Json<UpdateCenterSettingsRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let Json(payload) = match request {
        Ok(value) => value,
        Err(_) => return invalid_request(&auth.locale).into_response(),
    };
    let registry_url = match validate_registry_url(&payload.registry_url) {
        Ok(url) => url,
        Err(detail) => {
            return settings_invalid(&auth.locale, detail);
        }
    };
    let mirror_base_url = match validate_mirror_base_url(&payload.mirror_base_url) {
        Ok(url) => url,
        Err(detail) => {
            return settings_invalid(&auth.locale, detail);
        }
    };
    if !(MIN_CAPABILITY_INDEX_TTL_SECONDS..=MAX_CAPABILITY_INDEX_TTL_SECONDS)
        .contains(&payload.index_ttl_seconds)
    {
        return settings_invalid(
            &auth.locale,
            format!(
                "indexTtlSeconds must be between {MIN_CAPABILITY_INDEX_TTL_SECONDS} and {MAX_CAPABILITY_INDEX_TTL_SECONDS}"
            ),
        );
    }

    let doc = match state.system_config.get() {
        Ok(doc) => doc,
        Err(_) => {
            return CapabilityCenterApiError(CapabilityCenterError::StorageFailed, auth.locale)
                .into_response();
        }
    };
    let revision = payload
        .revision
        .filter(|r| !r.trim().is_empty())
        .unwrap_or(doc.revision);

    let registry_overridden = doc
        .items
        .iter()
        .any(|i| i.path == "capabilityCenter.registryUrl" && i.overridden_by_environment);
    let mirror_overridden = doc
        .items
        .iter()
        .any(|i| i.path == "capabilityCenter.mirrorBaseUrl" && i.overridden_by_environment);

    let mut changes = Vec::new();
    if !registry_overridden {
        changes.push(SystemConfigChange {
            path: "capabilityCenter.registryUrl".into(),
            value: serde_json::Value::String(registry_url.clone()),
        });
    }
    if !mirror_overridden {
        changes.push(SystemConfigChange {
            path: "capabilityCenter.mirrorBaseUrl".into(),
            value: serde_json::Value::String(mirror_base_url.clone()),
        });
    }
    changes.push(SystemConfigChange {
        path: "capabilityCenter.indexTtlSeconds".into(),
        value: serde_json::json!(payload.index_ttl_seconds),
    });

    match state.system_config.update(&revision, changes, false) {
        Ok(result) => {
            if result
                .changed_paths
                .iter()
                .any(|p| p.starts_with("capabilityCenter."))
            {
                state.capability_registry.invalidate_cache().await;
            }
            let effective = state.capability_registry.config_snapshot();
            Json(ApiResponse::protocol_success(UpdateCenterSettingsResponse {
                revision: result.revision,
                registry_url: effective.registry_url,
                mirror_base_url: effective.mirror_base_url,
                index_ttl_seconds: effective.index_ttl_seconds,
            }))
            .into_response()
        }
        Err(SystemConfigError::RevisionConflict) => (
            StatusCode::CONFLICT,
            Json(ApiResponse::<EmptyData>::protocol_error(
                "101038011",
                tron_i18n::t!("capabilities.center.settings_conflict", locale = &auth.locale)
                    .into_owned(),
            )),
        )
            .into_response(),
        Err(SystemConfigError::InvalidYaml(detail) | SystemConfigError::InvalidField(detail)) => {
            settings_invalid(&auth.locale, detail)
        }
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiResponse::<EmptyData>::protocol_error(
                "101038012",
                tron_i18n::t!(
                    "capabilities.center.settings_save_failed",
                    locale = &auth.locale
                )
                .into_owned(),
            )),
        )
            .into_response(),
    }
}

fn settings_invalid(locale: &str, detail: String) -> Response {
    (
        StatusCode::BAD_REQUEST,
        Json(ApiResponse::<EmptyData>::protocol_error(
            "101038010",
            format!(
                "{}: {detail}",
                tron_i18n::t!("capabilities.center.settings_invalid", locale = locale)
            ),
        )),
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InspectGithubRepoRequest {
    repo: String,
    tag: Option<String>,
}

async fn inspect_github(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    request: Result<Json<InspectGithubRepoRequest>, axum::extract::rejection::JsonRejection>,
) -> Result<Json<ApiResponse<GithubRepoInspection>>, CapabilityCenterApiError> {
    let Json(payload) = request.map_err(|_| invalid_request(&auth.locale))?;
    let inspection = state
        .capability_registry
        .inspect_github_repo(&payload.repo, payload.tag.as_deref())
        .await
        .map_err(|e| CapabilityCenterApiError(e, auth.locale))?;
    Ok(Json(ApiResponse::protocol_success(inspection)))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedDependencyResponse {
    pack_id: String,
    name: String,
    /// Packs whose manifest requires this dependency.
    required_by: Vec<String>,
    required_version: String,
    resolved_version: Option<String>,
    resolved_release_id: Option<String>,
    /// `Installed`, `WillInstall`, `UpgradeRequired` or `Missing`.
    status: center::ResolvedDependencyStatus,
}

impl From<center::ResolvedDependencyView> for ResolvedDependencyResponse {
    fn from(view: center::ResolvedDependencyView) -> Self {
        Self {
            pack_id: view.pack_id,
            name: view.name,
            required_by: view.required_by,
            required_version: view.required_version,
            resolved_version: view.resolved_version,
            resolved_release_id: view.resolved_release_id,
            status: view.status,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailResponse {
    pack: CenterPack,
    manifest: serde_json::Value,
    readme: Option<String>,
    readme_url: Option<String>,
    release_notes: Option<String>,
    signing_key_id: Option<String>,
    sha256: String,
    installable: bool,
    install_block_reason: Option<String>,
    /// The release's dependency closure resolved against the installed packs
    /// and the market; direct dependencies come first.
    resolved_dependencies: Vec<ResolvedDependencyResponse>,
}

async fn detail(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ApiResponse<DetailResponse>>, CapabilityCenterApiError> {
    let detail = state
        .capability_registry
        .resolve_release(&id, &auth.locale)
        .await
        .map_err(|e| CapabilityCenterApiError(e, auth.locale.clone()))?;
    let local = center::installed(&state.agent_framework, &auth.locale)
        .await
        .map_err(|e| CapabilityCenterApiError(e, auth.locale.clone()))?;
    let plan = center::resolve_install_plan(&detail, &state.capability_registry, &local).await;
    let (resolved_dependencies, install_block_reason) = match plan {
        Ok(plan) => {
            let reason = center::validate_release_with_plan(&detail, &local, &plan)
                .err()
                .map(|e| center::install_block_message(e, &auth.locale));
            (plan.dependencies, reason)
        }
        Err(block) => (
            Vec::new(),
            Some(center::install_block_message(block, &auth.locale)),
        ),
    };
    let pack = local.iter().find(|p| p.id == detail.pack_id);
    Ok(Json(ApiResponse::protocol_success(DetailResponse {
        pack: CenterPack::from_resolved_detail(&detail, pack, &auth.locale),
        manifest: detail.manifest_value,
        readme: detail.readme,
        readme_url: detail.readme_url,
        release_notes: detail.release_notes,
        signing_key_id: detail.signing_key_id,
        sha256: detail.expected_sha256.unwrap_or_default(),
        installable: install_block_reason.is_none(),
        install_block_reason,
        resolved_dependencies: resolved_dependencies.into_iter().map(Into::into).collect(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseReadmeQuery {
    file: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseReadmeResponse {
    file: String,
    readme_url: String,
    content: String,
}

async fn release_readme(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    axum::extract::Query(query): axum::extract::Query<ReleaseReadmeQuery>,
) -> Result<Json<ApiResponse<ReleaseReadmeResponse>>, CapabilityCenterApiError> {
    let file_name = query.file.trim().to_owned();
    let result = state
        .capability_registry
        .fetch_release_readme_file(&id, &file_name)
        .await
        .map_err(|e| CapabilityCenterApiError(e, auth.locale.clone()))?;
    match result {
        Some((readme_url, content)) => Ok(Json(ApiResponse::protocol_success(
            ReleaseReadmeResponse {
                file: file_name,
                readme_url,
                content,
            },
        ))),
        None => Err(CapabilityCenterApiError(
            CapabilityCenterError::ReleaseUnavailable,
            auth.locale,
        )),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VersionsRequest {
    #[serde(default = "one")]
    current: u64,
    #[serde(default = "twenty")]
    size: u64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionResponse {
    release_id: String,
    version: String,
}
#[derive(Serialize)]
struct VersionsResponse {
    current: u64,
    size: u64,
    total: u64,
    records: Vec<VersionResponse>,
}

async fn versions(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    query: Result<Query<VersionsRequest>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<ApiResponse<VersionsResponse>>, CapabilityCenterApiError> {
    let Query(q) = query.map_err(|_| invalid_request(&auth.locale))?;
    let (records, total) = center::versions(&state.capability_registry, &id, q.current, q.size)
        .await
        .map_err(|e| CapabilityCenterApiError(e, auth.locale))?;
    Ok(Json(ApiResponse::protocol_success(VersionsResponse {
        current: q.current,
        size: q.size,
        total,
        records: records
            .into_iter()
            .map(|(release_id, version)| VersionResponse {
                release_id,
                version,
            })
            .collect(),
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InstallRequest {
    expected_installed_version: Option<String>,
    expected_sha256: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EnqueuedInstallResponse {
    pack_id: String,
    pack_name: String,
    queue_item_id: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstallResponse {
    pack_id: String,
    version: String,
    enabled: bool,
    /// Queue item of the requested release; `enqueued` lists every install of
    /// the dependency-aware batch, the target last.
    item_id: String,
    /// `pending`, `succeeded` or `failed`.
    status: &'static str,
    enqueued: Vec<EnqueuedInstallResponse>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BatchInstallTarget {
    release_id: String,
    expected_installed_version: Option<String>,
    expected_sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BatchInstallRequest {
    targets: Vec<BatchInstallTarget>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BatchInstallResponse {
    /// Installs always run through the durable dependency-aware queue.
    status: &'static str,
    /// Every install of the merged batch, dependencies first.
    enqueued: Vec<EnqueuedInstallResponse>,
}

async fn resolve_install_release(
    state: &AppState,
    release_id: &str,
    expected_sha256: &str,
    locale: &str,
) -> Result<
    crate::application::capability::github_registry::ResolvedReleaseDetail,
    Box<Response>,
> {
    let expected_sha256 = expected_sha256.trim().to_ascii_lowercase();
    if !is_hex_sha256(&expected_sha256) {
        return Err(Box::new(invalid_request(locale).into_response()));
    }
    let detail = match state
        .capability_registry
        .resolve_release_for_install(release_id, locale, &expected_sha256)
        .await
    {
        Ok(detail) => detail,
        Err(CapabilityCenterError::IntegrityMismatch(_)) => {
            return Err(Box::new(rejected(
                tron_i18n::t!("capabilities.center.release_changed", locale = locale).into_owned(),
                locale,
            )));
        }
        Err(error) => {
            return Err(Box::new(
                CapabilityCenterApiError(error, locale.to_owned()).into_response(),
            ));
        }
    };
    if detail
        .expected_sha256
        .as_deref()
        .is_none_or(|sha| !sha.eq_ignore_ascii_case(&expected_sha256))
    {
        return Err(Box::new(rejected(
            tron_i18n::t!("capabilities.center.release_changed", locale = locale).into_owned(),
            locale,
        )));
    }
    Ok(detail)
}

fn enqueue_install_requests(
    state: &AppState,
    requests: &[center::CapabilityInstallRequest<'_>],
    locale: &str,
) -> Result<Vec<(crate::application::capability::CapabilityQueueItem, bool)>, Box<Response>> {
    state
        .agent_framework
        .enqueue_capability_install_batch(requests, locale)
        .map_err(|error| match error {
            CapabilityQueueEnqueueError::Full => (
                StatusCode::CONFLICT,
                Json(ApiResponse::protocol_error(
                    "CAPABILITY_QUEUE_FULL",
                    tron_i18n::t!("capabilities.queue.full", locale = locale).into_owned(),
                )),
            )
                .into_response(),
            CapabilityQueueEnqueueError::Conflict(message) => (
                StatusCode::CONFLICT,
                Json(ApiResponse::protocol_error(
                    "CAPABILITY_QUEUE_CONFLICT",
                    message,
                )),
            )
                .into_response(),
            CapabilityQueueEnqueueError::Unavailable(error) => {
                tracing::warn!(%error, "capability install queue enqueue failed");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(ApiResponse::protocol_error(
                        "CAPABILITY_QUEUE_UNAVAILABLE",
                        tron_i18n::t!("capabilities.queue.unavailable", locale = locale)
                            .into_owned(),
                    )),
                )
                    .into_response()
            }
        })
        .map_err(Box::new)
}

fn enqueued_install_responses(
    enqueued: Vec<(crate::application::capability::CapabilityQueueItem, bool)>,
) -> Vec<EnqueuedInstallResponse> {
    enqueued
        .into_iter()
        .map(|(item, _)| EnqueuedInstallResponse {
            pack_id: item.pack_id,
            pack_name: item.pack_name,
            queue_item_id: item.id,
        })
        .collect()
}

async fn install(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    Path(id): Path<String>,
    request: Result<Json<InstallRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let request = match request {
        Ok(Json(request)) => request,
        Err(_) => return invalid_request(&auth.locale).into_response(),
    };
    let detail =
        match resolve_install_release(&state, &id, &request.expected_sha256, &auth.locale).await {
            Ok(detail) => detail,
            Err(response) => return *response,
        };
    let local = match center::installed(&state.agent_framework, &auth.locale).await {
        Ok(local) => local,
        Err(e) => return CapabilityCenterApiError(e, auth.locale).into_response(),
    };
    let plan = match center::resolve_install_plan(&detail, &state.capability_registry, &local).await
    {
        Ok(plan) => plan,
        Err(error) => {
            return rejected(
                center::install_block_message(error, &auth.locale),
                &auth.locale,
            );
        }
    };
    if let Err(error) = center::validate_release_with_plan(&detail, &local, &plan) {
        return rejected(
            center::install_block_message(error, &auth.locale),
            &auth.locale,
        );
    }
    let existing = local.iter().find(|p| p.id == detail.pack_id);
    if existing.map(|p| &p.version) != request.expected_installed_version.as_ref() {
        return rejected(
            tron_i18n::t!("capabilities.center.version_changed", locale = &auth.locale)
                .into_owned(),
            &auth.locale,
        );
    }
    let enabled = existing.is_some_and(|p| p.effective);
    // The plan is topological: dependencies first, the requested release last.
    let requests = plan.install_requests(&local);
    let enqueued = match enqueue_install_requests(&state, &requests, &auth.locale) {
        Ok(enqueued) => enqueued,
        Err(response) => return *response,
    };
    let item_id = enqueued
        .iter()
        .rev()
        .find(|(item, _)| item.pack_id == detail.pack_id)
        .map(|(item, _)| item.id.clone())
        .unwrap_or_default();
    Json(ApiResponse::protocol_success(InstallResponse {
        pack_id: detail.pack_id,
        version: detail.version,
        enabled,
        item_id,
        status: "pending",
        enqueued: enqueued_install_responses(enqueued),
    }))
    .into_response()
}

async fn install_batch(
    auth: RequestAuthContext,
    State(state): State<AppState>,
    request: Result<Json<BatchInstallRequest>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let request = match request {
        Ok(Json(request)) => request,
        Err(_) => return invalid_request(&auth.locale).into_response(),
    };
    if request.targets.is_empty() || request.targets.len() > 100 {
        return invalid_request(&auth.locale).into_response();
    }
    let local = match center::installed(&state.agent_framework, &auth.locale).await {
        Ok(local) => local,
        Err(error) => return CapabilityCenterApiError(error, auth.locale.clone()).into_response(),
    };
    let mut plans = Vec::with_capacity(request.targets.len());
    let mut requested_packs = std::collections::BTreeSet::new();
    for target in &request.targets {
        let detail = match resolve_install_release(
            &state,
            &target.release_id,
            &target.expected_sha256,
            &auth.locale,
        )
        .await
        {
            Ok(detail) => detail,
            Err(response) => return *response,
        };
        if !requested_packs.insert(detail.pack_id.clone()) {
            return invalid_request(&auth.locale).into_response();
        }
        let existing = local.iter().find(|p| p.id == detail.pack_id);
        if existing.map(|p| &p.version) != target.expected_installed_version.as_ref() {
            return rejected(
                tron_i18n::t!("capabilities.center.version_changed", locale = &auth.locale)
                    .into_owned(),
                &auth.locale,
            );
        }
        let plan = match center::resolve_install_plan(
            &detail,
            &state.capability_registry,
            &local,
        )
        .await
        {
            Ok(plan) => plan,
            Err(error) => {
                return rejected(
                    center::install_block_message(error, &auth.locale),
                    &auth.locale,
                );
            }
        };
        if let Err(error) = center::validate_release_with_plan(&detail, &local, &plan) {
            return rejected(
                center::install_block_message(error, &auth.locale),
                &auth.locale,
            );
        }
        plans.push(plan);
    }
    let batch = match center::merge_install_plans(&plans, &local) {
        Ok(batch) => batch,
        Err(error) => {
            return rejected(
                center::install_block_message(error, &auth.locale),
                &auth.locale,
            );
        }
    };
    let requests = batch.install_requests(&local);
    let enqueued = match enqueue_install_requests(&state, &requests, &auth.locale) {
        Ok(enqueued) => enqueued,
        Err(response) => return *response,
    };
    Json(ApiResponse::protocol_success(BatchInstallResponse {
        status: "pending",
        enqueued: enqueued_install_responses(enqueued),
    }))
    .into_response()
}

fn rejected(error: String, locale: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(ApiResponse::protocol_error(
            "101038003",
            format!(
                "{}: {error}",
                tron_i18n::t!("capabilities.center.install_incomplete", locale = locale)
            ),
        )),
    )
        .into_response()
}

fn invalid_request(locale: &str) -> CapabilityCenterApiError {
    CapabilityCenterApiError(
        CapabilityCenterError::InvalidRequest(tron_i18n::Message::new(
            "capabilities.center.invalid_request",
        )),
        locale.into(),
    )
}
