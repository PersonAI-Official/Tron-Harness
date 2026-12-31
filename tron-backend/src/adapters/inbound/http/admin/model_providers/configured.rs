use crate::{
    app::AppState,
    application::model_provider::ConfiguredProviderCommand,
    domain::{
        model::{
            ConfiguredModelProvider, ConfiguredProviderError, ConfiguredProviderModel,
            ConfiguredProviderModelType, ConfiguredProviderProtocol, ModelInputCapability,
        },
        reasoning::ReasoningEffort,
    },
    response::{ApiResponse, EmptyData},
    shared::locale::SupportedLocale,
};
use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CreateConfiguredProviderRequest {
    provider_type: Option<String>,
    display_name: String,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    api_key: Option<String>,
    request_headers: BTreeMap<String, String>,
    enabled: bool,
    #[serde(default)]
    default_reasoning_efforts: Vec<ReasoningEffort>,
    #[serde(default)]
    max_request_bytes: Option<usize>,
    models: Vec<ConfiguredProviderModel>,
}
impl CreateConfiguredProviderRequest {
    fn command(self) -> ConfiguredProviderCommand {
        ConfiguredProviderCommand {
            provider_type: self.provider_type,
            display_name: self.display_name,
            protocol: self.protocol,
            base_url: self.base_url,
            api_key: self.api_key,
            request_headers: self.request_headers,
            enabled: self.enabled,
            default_reasoning_efforts: self.default_reasoning_efforts,
            max_request_bytes: self.max_request_bytes,
            models: self.models,
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct UpdateConfiguredProviderRequest {
    provider_type: Option<String>,
    display_name: String,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    api_key: Option<String>,
    request_headers: BTreeMap<String, String>,
    enabled: bool,
    #[serde(default)]
    default_reasoning_efforts: Vec<ReasoningEffort>,
    #[serde(default)]
    max_request_bytes: Option<usize>,
    models: Vec<ConfiguredProviderModel>,
}
impl UpdateConfiguredProviderRequest {
    fn command(self) -> ConfiguredProviderCommand {
        ConfiguredProviderCommand {
            provider_type: self.provider_type,
            display_name: self.display_name,
            protocol: self.protocol,
            base_url: self.base_url,
            api_key: self.api_key,
            request_headers: self.request_headers,
            enabled: self.enabled,
            default_reasoning_efforts: self.default_reasoning_efforts,
            max_request_bytes: self.max_request_bytes,
            models: self.models,
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfiguredModelResponse {
    logical_model_code: Option<String>,
    model_type: ConfiguredProviderModelType,
    model_code: String,
    model_id: String,
    name: String,
    dimension: Option<u32>,
    context_window_tokens: Option<u32>,
    max_output_tokens: Option<u32>,
    reasoning: bool,
    supported_reasoning_efforts: Vec<ReasoningEffort>,
    default_reasoning_effort: Option<ReasoningEffort>,
    supports_developer_role: bool,
    supports_response_steer: bool,
    input_capabilities: Vec<ModelInputCapability>,
    enabled: bool,
}
impl ConfiguredModelResponse {
    fn from_model(provider: &ConfiguredModelProvider, model: &ConfiguredProviderModel) -> Self {
        Self {
            logical_model_code: model.logical_model_code.clone(),
            model_type: model.model_type,
            model_code: model.model_code.clone().unwrap_or_default(),
            model_id: model.model_id.clone(),
            name: model.name.clone(),
            dimension: model.dimension,
            context_window_tokens: model.context_window_tokens,
            max_output_tokens: model.max_output_tokens,
            reasoning: model.reasoning,
            supported_reasoning_efforts: model.supported_reasoning_efforts.clone(),
            default_reasoning_effort: model.default_reasoning_effort,
            supports_developer_role: model.supports_developer_role,
            supports_response_steer: provider.effective_supports_response_steer(model),
            input_capabilities: model.input_capabilities.clone(),
            enabled: model.enabled,
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListConfiguredProviderResponse {
    provider_id: String,
    provider_type: Option<String>,
    display_name: String,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    has_api_key: bool,
    api_key_summary: Option<String>,
    request_headers: BTreeMap<String, String>,
    enabled: bool,
    default_reasoning_efforts: Vec<ReasoningEffort>,
    max_request_bytes: Option<usize>,
    models: Vec<ConfiguredModelResponse>,
    created_at: i64,
    updated_at: i64,
}
impl From<ConfiguredModelProvider> for ListConfiguredProviderResponse {
    fn from(provider: ConfiguredModelProvider) -> Self {
        let models = provider
            .models
            .iter()
            .map(|model| ConfiguredModelResponse::from_model(&provider, model))
            .collect();
        Self {
            provider_id: provider.provider_id,
            provider_type: provider.provider_type,
            display_name: provider.display_name,
            protocol: provider.protocol,
            base_url: provider.base_url,
            has_api_key: !provider.encrypted_api_key.is_empty(),
            api_key_summary: provider.api_key_summary,
            request_headers: provider.request_headers,
            enabled: provider.enabled,
            default_reasoning_efforts: provider.default_reasoning_efforts,
            max_request_bytes: provider.max_request_bytes,
            models,
            created_at: provider.created_at,
            updated_at: provider.updated_at,
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct GetConfiguredProviderResponse {
    provider_id: String,
    provider_type: Option<String>,
    display_name: String,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    has_api_key: bool,
    api_key_summary: Option<String>,
    request_headers: BTreeMap<String, String>,
    enabled: bool,
    default_reasoning_efforts: Vec<ReasoningEffort>,
    max_request_bytes: Option<usize>,
    models: Vec<ConfiguredModelResponse>,
    created_at: i64,
    updated_at: i64,
}
impl From<ConfiguredModelProvider> for GetConfiguredProviderResponse {
    fn from(provider: ConfiguredModelProvider) -> Self {
        let models = provider
            .models
            .iter()
            .map(|model| ConfiguredModelResponse::from_model(&provider, model))
            .collect();
        Self {
            provider_id: provider.provider_id,
            provider_type: provider.provider_type,
            display_name: provider.display_name,
            protocol: provider.protocol,
            base_url: provider.base_url,
            has_api_key: !provider.encrypted_api_key.is_empty(),
            api_key_summary: provider.api_key_summary,
            request_headers: provider.request_headers,
            enabled: provider.enabled,
            default_reasoning_efforts: provider.default_reasoning_efforts,
            max_request_bytes: provider.max_request_bytes,
            models,
            created_at: provider.created_at,
            updated_at: provider.updated_at,
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreateConfiguredProviderResponse {
    provider_id: String,
    provider_type: Option<String>,
    display_name: String,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    has_api_key: bool,
    api_key_summary: Option<String>,
    request_headers: BTreeMap<String, String>,
    enabled: bool,
    default_reasoning_efforts: Vec<ReasoningEffort>,
    max_request_bytes: Option<usize>,
    models: Vec<ConfiguredModelResponse>,
    created_at: i64,
    updated_at: i64,
}
impl From<ConfiguredModelProvider> for CreateConfiguredProviderResponse {
    fn from(provider: ConfiguredModelProvider) -> Self {
        let models = provider
            .models
            .iter()
            .map(|model| ConfiguredModelResponse::from_model(&provider, model))
            .collect();
        Self {
            provider_id: provider.provider_id,
            provider_type: provider.provider_type,
            display_name: provider.display_name,
            protocol: provider.protocol,
            base_url: provider.base_url,
            has_api_key: !provider.encrypted_api_key.is_empty(),
            api_key_summary: provider.api_key_summary,
            request_headers: provider.request_headers,
            enabled: provider.enabled,
            default_reasoning_efforts: provider.default_reasoning_efforts,
            max_request_bytes: provider.max_request_bytes,
            models,
            created_at: provider.created_at,
            updated_at: provider.updated_at,
        }
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateConfiguredProviderResponse {
    provider_id: String,
    provider_type: Option<String>,
    display_name: String,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    has_api_key: bool,
    api_key_summary: Option<String>,
    request_headers: BTreeMap<String, String>,
    enabled: bool,
    default_reasoning_efforts: Vec<ReasoningEffort>,
    max_request_bytes: Option<usize>,
    models: Vec<ConfiguredModelResponse>,
    created_at: i64,
    updated_at: i64,
}
impl From<ConfiguredModelProvider> for UpdateConfiguredProviderResponse {
    fn from(provider: ConfiguredModelProvider) -> Self {
        let models = provider
            .models
            .iter()
            .map(|model| ConfiguredModelResponse::from_model(&provider, model))
            .collect();
        Self {
            provider_id: provider.provider_id,
            provider_type: provider.provider_type,
            display_name: provider.display_name,
            protocol: provider.protocol,
            base_url: provider.base_url,
            has_api_key: !provider.encrypted_api_key.is_empty(),
            api_key_summary: provider.api_key_summary,
            request_headers: provider.request_headers,
            enabled: provider.enabled,
            default_reasoning_efforts: provider.default_reasoning_efforts,
            max_request_bytes: provider.max_request_bytes,
            models,
            created_at: provider.created_at,
            updated_at: provider.updated_at,
        }
    }
}
pub(super) async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    match state.model_providers.list_configured_providers() {
        Ok(providers) => Json(ApiResponse::protocol_success(
            providers
                .into_iter()
                .map(ListConfiguredProviderResponse::from)
                .collect::<Vec<_>>(),
        ))
        .into_response(),
        Err(error) => error_response(error, &headers),
    }
}
pub(super) async fn get(
    State(state): State<AppState>,
    Path(provider_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    match state.model_providers.get_configured_provider(&provider_id) {
        Ok(provider) => Json(ApiResponse::protocol_success(
            GetConfiguredProviderResponse::from(provider),
        ))
        .into_response(),
        Err(error) => error_response(error, &headers),
    }
}
pub(super) async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: Result<Json<CreateConfiguredProviderRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = request else {
        return error_response(ConfiguredProviderError::InvalidModels, &headers);
    };
    match state.model_providers.create_configured_provider(request.command()) {
        Ok(provider) => Json(ApiResponse::protocol_success(
            CreateConfiguredProviderResponse::from(provider),
        ))
        .into_response(),
        Err(error) => error_response(error, &headers),
    }
}
pub(super) async fn update(
    State(state): State<AppState>,
    Path(provider_id): Path<String>,
    headers: HeaderMap,
    request: Result<Json<UpdateConfiguredProviderRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = request else {
        return error_response(ConfiguredProviderError::InvalidModels, &headers);
    };
    match state
        .model_providers
        .update_configured_provider(&provider_id, request.command())
    {
        Ok(provider) => Json(ApiResponse::protocol_success(
            UpdateConfiguredProviderResponse::from(provider),
        ))
        .into_response(),
        Err(error) => error_response(error, &headers),
    }
}
pub(super) async fn delete(
    State(state): State<AppState>,
    Path(provider_id): Path<String>,
    headers: HeaderMap,
) -> Response {
    match state.model_providers.delete_configured_provider(&provider_id) {
        Ok(()) => Json(ApiResponse::protocol_success(EmptyData {})).into_response(),
        Err(error) => error_response(error, &headers),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TestConfiguredModelRequest {
    provider_id: Option<String>,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    api_key: Option<String>,
    #[serde(default)]
    request_headers: BTreeMap<String, String>,
    model_id: String,
    #[serde(default)]
    model_type: ConfiguredProviderModelType,
    dimension: Option<u32>,
    context_window_tokens: Option<u32>,
    max_output_tokens: Option<u32>,
    #[serde(default)]
    reasoning: bool,
    #[serde(default)]
    supports_developer_role: bool,
    #[serde(default)]
    supports_response_steer: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TestConfiguredModelResponse {
    ok: bool,
    latency_ms: u64,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_preview: Option<String>,
}

const MODEL_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

fn format_probe_error(raw: String, api_key: &str) -> String {
    let message = match eliteforge_agent_official_plugin_model_http::decode_model_error(&raw) {
        Some(error) => error.to_string(),
        None => raw,
    };
    let message = if !api_key.is_empty() {
        message.replace(api_key, "***")
    } else {
        message
    };
    let trimmed = message.trim();
    if trimmed.chars().count() > 500 {
        format!("{}…", trimmed.chars().take(500).collect::<String>())
    } else {
        trimmed.to_owned()
    }
}

fn truncate_preview(text: &str) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() > 120 {
        format!("{}…", compact.chars().take(120).collect::<String>())
    } else {
        compact
    }
}

pub(super) async fn test_model(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: Result<Json<TestConfiguredModelRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = request else {
        return error_response(ConfiguredProviderError::InvalidModels, &headers);
    };
    let locale = SupportedLocale::from_request(
        headers
            .get("accept-language")
            .and_then(|header| header.to_str().ok()),
    );
    let model_id = request.model_id.trim();
    if model_id.is_empty() || model_id.len() > 256 || request.dimension == Some(0) {
        return error_response(ConfiguredProviderError::InvalidModels, &headers);
    }
    let Some(protocol) = request.model_type.protocol(request.protocol) else {
        return error_response(ConfiguredProviderError::InvalidModels, &headers);
    };
    if let Err(error) = crate::application::model_provider::validate_provider_connection(
        &request.base_url,
        &request.request_headers,
        request.api_key.as_deref(),
    ) {
        return error_response(error, &headers);
    }
    let explicit_key = request
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let api_key = match explicit_key {
        Some(key) => key,
        None => match request
            .provider_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(provider_id) => {
                let saved = match state.model_providers.get_configured_provider(provider_id) {
                    Ok(provider) => provider,
                    Err(error) => return error_response(error, &headers),
                };
                match state
                    .model_providers
                    .reveal_configured_api_key(&saved.encrypted_api_key)
                {
                    Ok(key) => key,
                    Err(_) => return error_response(ConfiguredProviderError::Storage, &headers),
                }
            }
            None => String::new(),
        },
    };
    let model_type = request.model_type.model_type();
    let supports_response_steer = if request.protocol == ConfiguredProviderProtocol::OpenAiResponses
        && request.model_type == ConfiguredProviderModelType::Text
    {
        request.supports_response_steer.unwrap_or_else(|| {
            crate::domain::model::default_supports_response_steer(
                request.protocol,
                request.model_type,
                model_id,
            )
        })
    } else {
        false
    };
    let max_tokens = if matches!(request.model_type, ConfiguredProviderModelType::Text) {
        Some(
            request
                .max_output_tokens
                .filter(|&value| value > 0)
                .map_or(1024, |value| value.min(1024)),
        )
    } else {
        None
    };
    let config = crate::application::model::RuntimeModelConfig {
        route: None,
        request_headers: request.request_headers,
        model_code: format!("PROBE:{model_id}"),
        protocol,
        model_type,
        base_url: request.base_url.trim().trim_end_matches('/').to_owned(),
        api_path: None,
        api_key: api_key.clone(),
        model_name: model_id.to_owned(),
        thinking_enabled: request.reasoning
            && request.model_type == ConfiguredProviderModelType::Text,
        supports_developer_role: request.supports_developer_role
            && request.protocol == ConfiguredProviderProtocol::OpenAiChatCompletions
            && request.model_type == ConfiguredProviderModelType::Text,
        supports_response_steer,
        reasoning_effort: None,
        responses_stateful_enabled: false,
        temperature: None,
        max_tokens,
        context_window_tokens: request
            .context_window_tokens
            .filter(|&value| value > 0)
            .or(Some(8_192)),
        top_p: None,
        max_retries: Some(0),
    };
    let started = std::time::Instant::now();
    let outcome: Result<(String, Option<String>), String> = match request.model_type {
        ConfiguredProviderModelType::Text => {
            match tokio::time::timeout(
                MODEL_PROBE_TIMEOUT,
                state.llm_runtime.probe_text_with_config(&config),
            )
            .await
            {
                Ok(Ok(output)) => Ok((
                    tron_i18n::t!("model_provider.test_ok", locale = locale).to_string(),
                    Some(truncate_preview(&output)),
                )),
                Ok(Err(error)) => Err(format_probe_error(error, &api_key)),
                Err(_) => Err(tron_i18n::t!(
                    "model_provider.test_timeout",
                    locale = locale,
                    seconds = MODEL_PROBE_TIMEOUT.as_secs()
                )
                .to_string()),
            }
        }
        ConfiguredProviderModelType::TextEmbedding
        | ConfiguredProviderModelType::MultimodalEmbedding => {
            let dimensions = request.dimension.map(|value| value as usize);
            match tokio::time::timeout(
                MODEL_PROBE_TIMEOUT,
                state
                    .llm_runtime
                    .probe_embedding_with_config(&config, dimensions),
            )
            .await
            {
                Ok(Ok(actual_dimension)) => Ok((
                    tron_i18n::t!(
                        "model_provider.test_embedding_ok",
                        locale = locale,
                        dimension = actual_dimension
                    )
                    .to_string(),
                    None,
                )),
                Ok(Err(error)) => Err(format_probe_error(error, &api_key)),
                Err(_) => Err(tron_i18n::t!(
                    "model_provider.test_timeout",
                    locale = locale,
                    seconds = MODEL_PROBE_TIMEOUT.as_secs()
                )
                .to_string()),
            }
        }
        ConfiguredProviderModelType::TextRerank
        | ConfiguredProviderModelType::MultimodalRerank => {
            match tokio::time::timeout(
                MODEL_PROBE_TIMEOUT,
                state.llm_runtime.probe_rerank_with_config(&config),
            )
            .await
            {
                Ok(Ok(count)) => Ok((
                    tron_i18n::t!(
                        "model_provider.test_rerank_ok",
                        locale = locale,
                        count = count
                    )
                    .to_string(),
                    None,
                )),
                Ok(Err(error)) => Err(format_probe_error(error, &api_key)),
                Err(_) => Err(tron_i18n::t!(
                    "model_provider.test_timeout",
                    locale = locale,
                    seconds = MODEL_PROBE_TIMEOUT.as_secs()
                )
                .to_string()),
            }
        }
        _ => Err(tron_i18n::t!("model_provider.test_unsupported_type", locale = locale).to_string()),
    };
    let latency_ms = started.elapsed().as_millis() as u64;
    let body = match outcome {
        Ok((message, output_preview)) => TestConfiguredModelResponse {
            ok: true,
            latency_ms,
            message,
            output_preview,
        },
        Err(message) => TestConfiguredModelResponse {
            ok: false,
            latency_ms,
            message,
            output_preview: None,
        },
    };
    Json(ApiResponse::protocol_success(body)).into_response()
}

pub(super) fn error_response(error: ConfiguredProviderError, headers: &HeaderMap) -> Response {
    let descriptor = error.descriptor();
    let locale = SupportedLocale::from_request(
        headers
            .get("accept-language")
            .and_then(|header| header.to_str().ok()),
    );
    let (status, message_key) = match descriptor.message_key {
        "model_provider.not_found" => (StatusCode::NOT_FOUND, "model_provider.not_found"),
        "model_provider.already_exists" => (StatusCode::CONFLICT, "model_provider.already_exists"),
        "model_provider.invalid_id" => (StatusCode::BAD_REQUEST, "model_provider.invalid_id"),
        "model_provider.invalid_name" => (StatusCode::BAD_REQUEST, "model_provider.invalid_name"),
        "model_provider.invalid_url" => (StatusCode::BAD_REQUEST, "model_provider.invalid_url"),
        "model_provider.invalid_headers" => {
            (StatusCode::BAD_REQUEST, "model_provider.invalid_headers")
        }
        "model_provider.invalid_models" => {
            (StatusCode::BAD_REQUEST, "model_provider.invalid_models")
        }
        "model_provider.invalid_model_ownership" => (
            StatusCode::BAD_REQUEST,
            "model_provider.invalid_model_ownership",
        ),
        "model_provider.conflict" => (StatusCode::CONFLICT, "model_provider.conflict"),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "model_provider.storage_failed",
        ),
    };
    (
        status,
        Json(ApiResponse::error(
            descriptor.code,
            tron_i18n::t!(message_key, locale = locale),
        )),
    )
        .into_response()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProviderListResponse {
    provider_code: String,
    source: &'static str,
    provider_type: Option<String>,
    person_ai_user_id: Option<String>,
    person_ai_username: Option<String>,
    display_name: String,
    status: crate::domain::model_provider::ProviderConnectionStatus,
    server_base_url: String,
    authorized_at: Option<i64>,
    authorization_expires_at: Option<i64>,
    last_sync_at: Option<i64>,
    last_error: Option<String>,
    catalog_model_count: usize,
    updated_at: i64,
}
impl From<crate::domain::model_provider::ProviderConnectionView> for ProviderListResponse {
    fn from(provider: crate::domain::model_provider::ProviderConnectionView) -> Self {
        Self {
            provider_code: provider.provider_code.storage_value().into(),
            source: "PersonAi",
            provider_type: Some("PersonAi".into()),
            person_ai_user_id: provider.person_ai_user_id,
            person_ai_username: provider.person_ai_username,
            display_name: provider.display_name,
            status: provider.status,
            server_base_url: provider.server_base_url,
            authorized_at: provider.authorized_at,
            authorization_expires_at: provider.authorization_expires_at,
            last_sync_at: provider.last_sync_at,
            last_error: provider.last_error,
            catalog_model_count: provider.catalog_model_count,
            updated_at: provider.updated_at,
        }
    }
}
impl From<ConfiguredModelProvider> for ProviderListResponse {
    fn from(provider: ConfiguredModelProvider) -> Self {
        Self {
            provider_code: provider.provider_id,
            source: "Custom",
            provider_type: provider.provider_type,
            person_ai_user_id: None,
            person_ai_username: None,
            display_name: provider.display_name,
            status: if provider.enabled {
                crate::domain::model_provider::ProviderConnectionStatus::Connected
            } else {
                crate::domain::model_provider::ProviderConnectionStatus::Disconnected
            },
            server_base_url: provider.base_url,
            authorized_at: None,
            authorization_expires_at: None,
            last_sync_at: None,
            last_error: None,
            catalog_model_count: provider.models.len(),
            updated_at: provider.updated_at,
        }
    }
}
