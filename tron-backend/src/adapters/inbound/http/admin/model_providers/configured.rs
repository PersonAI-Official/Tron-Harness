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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct DiscoverConfiguredModelsRequest {
    provider_id: Option<String>,
    provider_type: Option<String>,
    protocol: ConfiguredProviderProtocol,
    base_url: String,
    api_key: Option<String>,
    #[serde(default)]
    request_headers: BTreeMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoveredProviderModel {
    model_id: String,
    name: String,
    model_type: ConfiguredProviderModelType,
    #[serde(skip_serializing_if = "Option::is_none")]
    owned_by: Option<String>,
    context_window_tokens: Option<u32>,
    max_output_tokens: Option<u32>,
    reasoning: bool,
    input_capabilities: Vec<ModelInputCapability>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiscoverConfiguredModelsResponse {
    models: Vec<DiscoveredProviderModel>,
}

const DISCOVER_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);
const DISCOVER_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);
const DISCOVER_MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const DISCOVER_GEMINI_MAX_PAGES: usize = 5;

fn sanitize_discover_error(raw: String, api_key: &str) -> String {
    let message = if !api_key.is_empty() {
        raw.replace(api_key, "***")
    } else {
        raw
    };
    let trimmed = message.trim();
    if trimmed.chars().count() > 500 {
        format!("{}…", trimmed.chars().take(500).collect::<String>())
    } else {
        trimmed.to_owned()
    }
}

fn positive_u32(value: Option<&serde_json::Value>) -> Option<u32> {
    value
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v > 0 && v <= u32::MAX as u64)
        .map(|v| v as u32)
}

fn build_discover_headers(
    headers: &BTreeMap<String, String>,
) -> Result<reqwest::header::HeaderMap, ConfiguredProviderError> {
    let mut map = reqwest::header::HeaderMap::new();
    for (name, value) in headers {
        let header_name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| ConfiguredProviderError::InvalidHeaders)?;
        let header_value = reqwest::header::HeaderValue::from_str(value)
            .map_err(|_| ConfiguredProviderError::InvalidHeaders)?;
        map.insert(header_name, header_value);
    }
    Ok(map)
}

async fn read_bounded_json(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<serde_json::Value, &'static str> {
    let mut response = response;
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "read_failed")? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err("too_large");
        }
        buf.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&buf).map_err(|_| "invalid_json")
}

fn infer_openai_model_type(model_id: &str) -> ConfiguredProviderModelType {
    let lower = model_id.trim().to_ascii_lowercase();
    let bare = lower.rsplit('/').next().unwrap_or(&lower);
    if bare.contains("rerank") || bare.contains("bge-reranker") {
        if bare.contains("vl") || bare.contains("vision") || bare.contains("multimodal") {
            ConfiguredProviderModelType::MultimodalRerank
        } else {
            ConfiguredProviderModelType::TextRerank
        }
    } else if bare.contains("embed")
        || bare.contains("bge-")
        || bare.starts_with("text-embedding")
    {
        if bare.contains("vl") || bare.contains("vision") || bare.contains("multimodal") {
            ConfiguredProviderModelType::MultimodalEmbedding
        } else {
            ConfiguredProviderModelType::TextEmbedding
        }
    } else if bare.contains("realtime") {
        ConfiguredProviderModelType::RealtimeSpeech
    } else if bare.contains("whisper")
        || bare.contains("transcribe")
        || bare.contains("asr")
        || bare.contains("stt")
    {
        ConfiguredProviderModelType::SpeechRecognition
    } else if bare.contains("tts")
        || bare.starts_with("gpt-4o-mini-tts")
        || bare.contains("speech-synthesis")
    {
        ConfiguredProviderModelType::SpeechSynthesis
    } else if bare.contains("dall-e")
        || bare.contains("gpt-image")
        || bare.contains("imagen")
        || bare.contains("flux")
        || bare.contains("stable-diffusion")
        || bare.contains("sdxl")
    {
        ConfiguredProviderModelType::Image
    } else if bare.contains("sora") || bare.contains("veo") || bare.contains("video-gen") {
        ConfiguredProviderModelType::Video
    } else {
        ConfiguredProviderModelType::Text
    }
}

fn normalize_capabilities(
    model_type: ConfiguredProviderModelType,
    raw: Vec<ModelInputCapability>,
) -> Vec<ModelInputCapability> {
    let mut caps = Vec::new();
    let push_unique = |list: &mut Vec<ModelInputCapability>, cap: ModelInputCapability| {
        if !list.contains(&cap) {
            list.push(cap);
        }
    };
    match model_type {
        ConfiguredProviderModelType::Text => {
            push_unique(&mut caps, ModelInputCapability::Text);
            for cap in raw {
                if cap == ModelInputCapability::Image {
                    push_unique(&mut caps, cap);
                }
            }
        }
        ConfiguredProviderModelType::TextEmbedding | ConfiguredProviderModelType::TextRerank => {
            caps.push(ModelInputCapability::Text);
        }
        ConfiguredProviderModelType::MultimodalEmbedding
        | ConfiguredProviderModelType::MultimodalRerank => {
            for cap in raw {
                push_unique(&mut caps, cap);
            }
            if !caps.iter().any(|c| *c != ModelInputCapability::Text) {
                push_unique(&mut caps, ModelInputCapability::Image);
            }
        }
        ConfiguredProviderModelType::SpeechRecognition => {
            for cap in raw {
                push_unique(&mut caps, cap);
            }
            if caps.is_empty() {
                caps.push(ModelInputCapability::Audio);
            }
        }
        ConfiguredProviderModelType::RealtimeSpeech => {
            for cap in raw {
                push_unique(&mut caps, cap);
            }
            if caps.is_empty() {
                caps.push(ModelInputCapability::Text);
                caps.push(ModelInputCapability::Audio);
            }
        }
        _ => {
            for cap in raw {
                push_unique(&mut caps, cap);
            }
            if caps.is_empty() {
                caps.push(ModelInputCapability::Text);
            }
        }
    }
    caps
}

fn parse_preset_capabilities(preset: &super::presets::PresetModel) -> Vec<ModelInputCapability> {
    let mut caps = Vec::new();
    for item in &preset.input_capabilities {
        match item.as_str() {
            "text" => caps.push(ModelInputCapability::Text),
            "image" => caps.push(ModelInputCapability::Image),
            "audio" => caps.push(ModelInputCapability::Audio),
            "video" => caps.push(ModelInputCapability::Video),
            _ => {}
        }
    }
    caps
}

fn enrich_discovered_model(
    provider_type: Option<&str>,
    mut model: DiscoveredProviderModel,
) -> DiscoveredProviderModel {
    if let Some(preset) = super::presets::lookup_model(provider_type, &model.model_id) {
        if model.name.trim().is_empty() || model.name == model.model_id {
            model.name = preset.name.clone();
        }
        if model.context_window_tokens.is_none() {
            model.context_window_tokens = preset.context_window_tokens;
        }
        if !model.reasoning && model.model_type == ConfiguredProviderModelType::Text {
            model.reasoning = preset.reasoning;
        }
        if model.input_capabilities.len() <= 1 {
            let preset_caps = parse_preset_capabilities(preset);
            if !preset_caps.is_empty() {
                model.input_capabilities.extend(preset_caps);
            }
        }
    }
    if model.model_type != ConfiguredProviderModelType::Text {
        model.reasoning = false;
    }
    if model.name.trim().is_empty() {
        model.name = model.model_id.clone();
    }
    model.input_capabilities = normalize_capabilities(model.model_type, model.input_capabilities);
    model
}

fn parse_openai_discovered_models(
    value: &serde_json::Value,
    protocol: ConfiguredProviderProtocol,
    provider_type: Option<&str>,
) -> Result<Vec<DiscoveredProviderModel>, &'static str> {
    let items = if let Some(arr) = value.get("data").and_then(serde_json::Value::as_array) {
        arr
    } else if let Some(arr) = value.get("models").and_then(serde_json::Value::as_array) {
        arr
    } else if let Some(arr) = value.as_array() {
        arr
    } else {
        return Err("invalid_json");
    };
    let mut models = Vec::with_capacity(items.len());
    for item in items {
        let Some(model_id) = item
            .get("id")
            .or_else(|| item.get("model"))
            .or_else(|| item.get("name"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 256)
        else {
            continue;
        };
        let model_type = infer_openai_model_type(model_id);
        if model_type.protocol(protocol).is_none() {
            continue;
        }
        let name = item
            .get("display_name")
            .or_else(|| item.get("displayName"))
            .or_else(|| item.get("name"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 200)
            .unwrap_or(model_id)
            .to_owned();
        let owned_by = item
            .get("owned_by")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
        let context_window_tokens = positive_u32(item.get("context_length"))
            .or_else(|| positive_u32(item.get("max_context_length")))
            .or_else(|| positive_u32(item.get("context_window")))
            .or_else(|| positive_u32(item.get("contextWindowTokens")))
            .or_else(|| positive_u32(item.get("input_token_limit")))
            .or_else(|| positive_u32(item.get("inputTokenLimit")));
        let max_output_tokens = positive_u32(item.get("max_output_tokens"))
            .or_else(|| positive_u32(item.get("max_completion_tokens")))
            .or_else(|| positive_u32(item.get("maxOutputTokens")))
            .or_else(|| positive_u32(item.get("outputTokenLimit")))
            .or_else(|| {
                item.get("top_provider")
                    .and_then(|tp| positive_u32(tp.get("max_completion_tokens")))
            });
        let reasoning = item
            .get("reasoning")
            .and_then(serde_json::Value::as_bool)
            .or_else(|| item.get("thinking").and_then(serde_json::Value::as_bool))
            .unwrap_or(false);
        let mut input_capabilities = Vec::new();
        if let Some(modalities) = item
            .get("architecture")
            .and_then(|a| a.get("input_modalities"))
            .and_then(serde_json::Value::as_array)
        {
            for modality in modalities {
                match modality
                    .as_str()
                    .map(|s| s.to_ascii_lowercase())
                    .as_deref()
                {
                    Some("text") => input_capabilities.push(ModelInputCapability::Text),
                    Some("image") => input_capabilities.push(ModelInputCapability::Image),
                    Some("audio") => input_capabilities.push(ModelInputCapability::Audio),
                    Some("video") => input_capabilities.push(ModelInputCapability::Video),
                    _ => {}
                }
            }
        }
        let discovered = enrich_discovered_model(
            provider_type,
            DiscoveredProviderModel {
                model_id: model_id.to_owned(),
                name,
                model_type,
                owned_by,
                context_window_tokens,
                max_output_tokens,
                reasoning,
                input_capabilities,
            },
        );
        models.push(discovered);
    }
    Ok(models)
}

fn parse_gemini_discovered_models(
    value: &serde_json::Value,
    protocol: ConfiguredProviderProtocol,
    provider_type: Option<&str>,
) -> Result<(Vec<DiscoveredProviderModel>, Option<String>), &'static str> {
    let items = value
        .get("models")
        .and_then(serde_json::Value::as_array)
        .ok_or("invalid_json")?;
    let next_page_token = value
        .get("nextPageToken")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let mut models = Vec::with_capacity(items.len());
    for item in items {
        let Some(raw_name) = item
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
        else {
            continue;
        };
        let model_id = raw_name.strip_prefix("models/").unwrap_or(raw_name).trim();
        if model_id.is_empty() || model_id.len() > 256 {
            continue;
        }
        let methods: Vec<&str> = item
            .get("supportedGenerationMethods")
            .and_then(serde_json::Value::as_array)
            .map(|arr| arr.iter().filter_map(serde_json::Value::as_str).collect())
            .unwrap_or_default();
        let can_generate = methods.is_empty()
            || methods
                .iter()
                .any(|m| matches!(*m, "generateContent" | "streamGenerateContent"));
        let model_type = if can_generate {
            ConfiguredProviderModelType::Text
        } else {
            // Skip embedding-only or unsupported models under GoogleGemini protocol.
            continue;
        };
        if model_type.protocol(protocol).is_none() {
            continue;
        }
        let name = item
            .get("displayName")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 200)
            .unwrap_or(model_id)
            .to_owned();
        let context_window_tokens = positive_u32(item.get("inputTokenLimit"));
        let max_output_tokens = positive_u32(item.get("outputTokenLimit"));
        let reasoning = item
            .get("thinking")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let discovered = enrich_discovered_model(
            provider_type,
            DiscoveredProviderModel {
                model_id: model_id.to_owned(),
                name,
                model_type,
                owned_by: Some("google".to_owned()),
                context_window_tokens,
                max_output_tokens,
                reasoning,
                input_capabilities: Vec::new(),
            },
        );
        models.push(discovered);
    }
    Ok((models, next_page_token))
}

pub(super) async fn discover_models(
    State(state): State<AppState>,
    headers: HeaderMap,
    request: Result<Json<DiscoverConfiguredModelsRequest>, JsonRejection>,
) -> Response {
    let Ok(Json(request)) = request else {
        return error_response(ConfiguredProviderError::InvalidModels, &headers);
    };
    let locale = SupportedLocale::from_request(
        headers
            .get("accept-language")
            .and_then(|header| header.to_str().ok()),
    );
    if let Err(error) = crate::application::model_provider::validate_provider_connection(
        &request.base_url,
        &request.request_headers,
        request.api_key.as_deref(),
    ) {
        return error_response(error, &headers);
    }
    let custom_headers = match build_discover_headers(&request.request_headers) {
        Ok(map) => map,
        Err(error) => return error_response(error, &headers),
    };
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
    let base_url = request.base_url.trim().trim_end_matches('/').to_owned();
    let client = state.runtime_http_client.clone();
    let protocol = request.protocol;
    let provider_type = request.provider_type.clone();
    let key_for_task = api_key.clone();

    let fetch_future = async move {
        let mut collected = Vec::new();
        match protocol {
            ConfiguredProviderProtocol::OpenAiChatCompletions
            | ConfiguredProviderProtocol::OpenAiResponses => {
                let url = format!("{base_url}/models");
                let mut builder = client
                    .get(&url)
                    .timeout(DISCOVER_REQUEST_TIMEOUT)
                    .headers(custom_headers);
                if !key_for_task.is_empty() {
                    builder = builder.bearer_auth(&key_for_task);
                }
                let response = builder
                    .send()
                    .await
                    .map_err(|error| ("failed", error.to_string()))?;
                if !response.status().is_success() {
                    let status = response.status();
                    let body = response.text().await.unwrap_or_default();
                    let detail = if body.trim().is_empty() {
                        format!("HTTP {status}")
                    } else {
                        format!("HTTP {status}: {body}")
                    };
                    return Err(("failed", detail));
                }
                let json = read_bounded_json(response, DISCOVER_MAX_RESPONSE_BYTES)
                    .await
                    .map_err(|code| (code, String::new()))?;
                let parsed = parse_openai_discovered_models(&json, protocol, provider_type.as_deref())
                    .map_err(|code| (code, String::new()))?;
                collected.extend(parsed);
            }
            ConfiguredProviderProtocol::GoogleGemini => {
                let gemini_base = if base_url.ends_with("/v1") || base_url.ends_with("/v1beta") {
                    base_url
                } else {
                    format!("{base_url}/v1beta")
                };
                let mut page_token: Option<String> = None;
                for _ in 0..DISCOVER_GEMINI_MAX_PAGES {
                    let mut url = reqwest::Url::parse(&format!("{gemini_base}/models"))
                        .map_err(|error| ("failed", error.to_string()))?;
                    {
                        let mut query = url.query_pairs_mut();
                        query.append_pair("pageSize", "200");
                        if let Some(token) = page_token.as_deref() {
                            query.append_pair("pageToken", token);
                        }
                    }
                    let mut builder = client
                        .get(url)
                        .timeout(DISCOVER_REQUEST_TIMEOUT)
                        .headers(custom_headers.clone());
                    if !key_for_task.is_empty() {
                        builder = builder.header("x-goog-api-key", &key_for_task);
                    }
                    let response = builder
                        .send()
                        .await
                        .map_err(|error| ("failed", error.to_string()))?;
                    if !response.status().is_success() {
                        let status = response.status();
                        let body = response.text().await.unwrap_or_default();
                        let detail = if body.trim().is_empty() {
                            format!("HTTP {status}")
                        } else {
                            format!("HTTP {status}: {body}")
                        };
                        return Err(("failed", detail));
                    }
                    let json = read_bounded_json(response, DISCOVER_MAX_RESPONSE_BYTES)
                        .await
                        .map_err(|code| (code, String::new()))?;
                    let (parsed, next_token) =
                        parse_gemini_discovered_models(&json, protocol, provider_type.as_deref())
                            .map_err(|code| (code, String::new()))?;
                    collected.extend(parsed);
                    match next_token {
                        Some(token) => page_token = Some(token),
                        None => break,
                    }
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        collected.retain(|m| seen.insert(m.model_id.clone()));
        collected.sort_by_key(|a| a.model_id.to_lowercase());
        Ok::<Vec<DiscoveredProviderModel>, (&'static str, String)>(collected)
    };

    match tokio::time::timeout(DISCOVER_TOTAL_TIMEOUT, fetch_future).await {
        Ok(Ok(models)) => {
            Json(ApiResponse::protocol_success(DiscoverConfiguredModelsResponse { models }))
                .into_response()
        }
        Ok(Err(("too_large", _))) => (
            StatusCode::BAD_GATEWAY,
            Json(ApiResponse::<EmptyData>::protocol_error(
                "101032012",
                tron_i18n::t!("model_provider.discover_response_too_large", locale = locale),
            )),
        )
            .into_response(),
        Ok(Err(("invalid_json", _))) => (
            StatusCode::BAD_GATEWAY,
            Json(ApiResponse::<EmptyData>::protocol_error(
                "101032013",
                tron_i18n::t!("model_provider.discover_invalid_response", locale = locale),
            )),
        )
            .into_response(),
        Ok(Err((_, detail))) => (
            StatusCode::BAD_GATEWAY,
            Json(ApiResponse::<EmptyData>::protocol_error(
                "101032014",
                tron_i18n::t!(
                    "model_provider.discover_failed",
                    locale = locale,
                    detail = sanitize_discover_error(detail, &api_key)
                ),
            )),
        )
            .into_response(),
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(ApiResponse::<EmptyData>::protocol_error(
                "101032015",
                tron_i18n::t!(
                    "model_provider.discover_timeout",
                    locale = locale,
                    seconds = DISCOVER_TOTAL_TIMEOUT.as_secs()
                ),
            )),
        )
            .into_response(),
    }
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
