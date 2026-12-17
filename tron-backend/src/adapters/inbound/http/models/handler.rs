use crate::{
    app::AppState,
    domain::reasoning::ReasoningEffort,
    domain::{
        model::{
            ConfiguredProviderError, ModelProtocol, ModelReadinessStatus, ModelReadinessSummary,
            ModelSelectOption, ModelType, ModelViewSourceKind,
        },
        model_provider::{
            ModelProviderCode, ModelSelection, ProviderCatalogModelStatus,
            ProviderConnectionStatus, ProviderRouteCode,
        },
    },
    response::ApiResponse,
    shared::locale::SupportedLocale,
};
use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelOptionsQuery {
    #[serde(default)]
    pub workspace_code: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderModelOptionVo {
    pub option_code: String,
    pub model_code: String,
    pub display_name: String,
    pub model_name: String,
    pub source_kind: ModelViewSourceKind,
    pub source_label: String,
    pub vendor: String,
    pub protocol: ModelProtocol,
    pub model_type: ModelType,
    pub enabled: bool,
    pub model_selection: ModelSelection,
    pub provider_code: Option<ModelProviderCode>,
    pub access_platform: Option<String>,
    pub upstream_vendor_name: Option<String>,
    pub remote_status: Option<ProviderCatalogModelStatus>,
    pub context_window_tokens: Option<u32>,
    pub quality_type: Option<crate::domain::model_provider::ProviderModelQuality>,
    pub input_coefficient: Option<f64>,
    pub cache_hit_coefficient: Option<f64>,
    pub output_coefficient: Option<f64>,
    pub supported_reasoning_efforts: Vec<ReasoningEffort>,
    pub default_reasoning_effort: Option<ReasoningEffort>,
    pub is_default: bool,
}
impl From<ModelSelectOption> for ProviderModelOptionVo {
    fn from(value: ModelSelectOption) -> Self {
        Self {
            option_code: value.option_code,
            model_code: value.model_code,
            display_name: value.display_name,
            model_name: value.model_name,
            source_kind: value.source_kind,
            source_label: value.source_label,
            vendor: value.vendor,
            protocol: value.protocol,
            model_type: value.model_type,
            enabled: value.enabled,
            model_selection: value.model_selection,
            provider_code: value.provider_code,
            access_platform: value.access_platform,
            upstream_vendor_name: value.upstream_vendor_name,
            remote_status: value.remote_status,
            context_window_tokens: value.context_window_tokens,
            quality_type: value.quality_type,
            input_coefficient: value.input_coefficient,
            cache_hit_coefficient: value.cache_hit_coefficient,
            output_coefficient: value.output_coefficient,
            supported_reasoning_efforts: value.supported_reasoning_efforts,
            default_reasoning_effort: value.default_reasoning_effort,
            is_default: value.is_default,
        }
    }
}
pub struct ProviderModelOptionsError {
    locale: SupportedLocale,
}
impl IntoResponse for ProviderModelOptionsError {
    fn into_response(self) -> Response {
        let descriptor = ConfiguredProviderError::Storage.descriptor();
        let message = tron_i18n::t!("models.handler.load_failed", locale = self.locale);
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(ApiResponse::protocol_error(descriptor.code, message)),
        )
            .into_response()
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelReadinessVo {
    pub status: ModelReadinessStatus,
    pub chat_ready: bool,
    pub auto_chat_ready: bool,
    pub configured_provider_count: usize,
    pub enabled_configured_provider_count: usize,
    pub available_text_model_count: usize,
    pub auto_chat_candidate_count: usize,
    pub person_ai_pack_active: bool,
    pub person_ai_status: Option<ProviderConnectionStatus>,
}

impl From<ModelReadinessSummary> for ModelReadinessVo {
    fn from(value: ModelReadinessSummary) -> Self {
        Self {
            status: value.status,
            chat_ready: value.chat_ready,
            auto_chat_ready: value.auto_chat_ready,
            configured_provider_count: value.configured_provider_count,
            enabled_configured_provider_count: value.enabled_configured_provider_count,
            available_text_model_count: value.available_text_model_count,
            auto_chat_candidate_count: value.auto_chat_candidate_count,
            person_ai_pack_active: value.person_ai_pack_active,
            person_ai_status: value.person_ai_status,
        }
    }
}

pub async fn get_model_readiness(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ApiResponse<ModelReadinessVo>>, ProviderModelOptionsError> {
    let locale = SupportedLocale::from_request(
        headers
            .get("accept-language")
            .and_then(|value| value.to_str().ok()),
    );
    let summary = state
        .models
        .chat_readiness()
        .map_err(|_| ProviderModelOptionsError { locale })?;
    Ok(Json(ApiResponse::protocol_success(ModelReadinessVo::from(
        summary,
    ))))
}

pub async fn list_select_options(
    State(state): State<AppState>,
    Query(query): Query<ProviderModelOptionsQuery>,
    headers: HeaderMap,
) -> Result<Json<ApiResponse<Vec<ProviderModelOptionVo>>>, ProviderModelOptionsError> {
    let locale = SupportedLocale::from_request(
        headers
            .get("accept-language")
            .and_then(|value| value.to_str().ok()),
    );
    let failure = || ProviderModelOptionsError { locale };
    let workspace_code = query.workspace_code;
    let mut records = state.models.list_select_options().map_err(|_| failure())?;
    let provider_records = state
        .model_providers
        .list_text_select_options(&workspace_code)
        .map_err(|_| failure())?;
    records.extend(provider_records.into_iter().map(|record| {
        ModelSelectOption {
            option_code: record.option_code,
            model_code: match (
                record.selection.model_code.as_deref(),
                record.selection.route_code,
            ) {
                (Some(code), _) => format!(
                    "PERSON_AI:FIXED:{}:{code}",
                    record
                        .selection
                        .quality_type
                        .map(|quality| quality.storage_value())
                        .unwrap_or("High")
                ),
                (_, Some(route)) => format!("PERSON_AI:ROUTE:{}", route.storage_value()),
                _ => String::new(),
            },
            display_name: record
                .selection
                .route_code
                .map_or(record.display_name, |route| {
                    provider_route_label(route, locale.as_str())
                }),
            model_name: record
                .selection
                .model_code
                .clone()
                .unwrap_or_else(|| "automatic".into()),
            source_kind: ModelViewSourceKind::Provider,
            source_label: record.access_platform.clone(),
            vendor: record
                .upstream_vendor_name
                .clone()
                .unwrap_or_else(|| record.access_platform.clone()),
            protocol: match record.model_type {
                crate::domain::model::ModelType::TextEmbedding => {
                    ModelProtocol::OpenAiCompatibleEmbedding
                }
                crate::domain::model::ModelType::TextRerank => ModelProtocol::Rerank,
                _ => ModelProtocol::OpenAiCompatible,
            },
            model_type: record.model_type,
            enabled: record.enabled,
            model_selection: record.selection,
            provider_code: Some(record.provider_code),
            access_platform: Some(record.access_platform),
            upstream_vendor_name: record.upstream_vendor_name,
            remote_status: Some(record.remote_status),
            context_window_tokens: record.context_window_tokens,
            quality_type: record.quality_type,
            input_coefficient: record.input_coefficient,
            cache_hit_coefficient: record.cache_hit_coefficient,
            output_coefficient: record.output_coefficient,
            supported_reasoning_efforts: record.supported_reasoning_efforts,
            default_reasoning_effort: record.default_reasoning_effort,
            is_default: record.is_default,
        }
    }));

    for kind in [
        crate::domain::model::AutoRouterKind::Embedding,
        crate::domain::model::AutoRouterKind::Rerank,
    ] {
        let code = format!("AUTO:{}", kind.code());
        let label_key = match kind {
            crate::domain::model::AutoRouterKind::Embedding => "models.router.embedding_label",
            _ => "models.router.rerank_label",
        };
        let label = tron_i18n::t!(label_key, locale = locale).into_owned();
        records.push(ModelSelectOption {
            option_code: code.clone(),
            model_code: code.clone(),
            display_name: label.clone(),
            model_name: label,
            source_kind: ModelViewSourceKind::Provider,
            source_label: tron_i18n::t!("models.router.source_label", locale = locale).into_owned(),
            vendor: String::new(),
            protocol: if matches!(kind, crate::domain::model::AutoRouterKind::Embedding) {
                ModelProtocol::OpenAiCompatibleEmbedding
            } else {
                ModelProtocol::Rerank
            },
            model_type: kind.model_type(),
            enabled: true,
            model_selection: ModelSelection::fixed(code),
            provider_code: None,
            access_platform: None,
            upstream_vendor_name: None,
            remote_status: None,
            context_window_tokens: None,
            quality_type: None,
            input_coefficient: None,
            cache_hit_coefficient: None,
            output_coefficient: None,
            supported_reasoning_efforts: vec![],
            default_reasoning_effort: None,
            is_default: false,
        });
    }
    Ok(Json(ApiResponse::protocol_success(
        records
            .into_iter()
            .map(ProviderModelOptionVo::from)
            .collect(),
    )))
}

/// Localized label for a PersonAI automatic route option.
fn provider_route_label(route: ProviderRouteCode, locale: &str) -> String {
    let key = match route {
        ProviderRouteCode::ChatAuto => "framework.auto_route.chat",
        ProviderRouteCode::EmbeddingAuto => "framework.auto_route.text_embedding",
        ProviderRouteCode::MultimodalEmbeddingAuto => "framework.auto_route.multimodal_embedding",
        ProviderRouteCode::RerankAuto => "framework.auto_route.rerank",
    };
    tron_i18n::translate(locale, key).into_owned()
}
