use super::{ModelProtocol, ModelType, ModelViewSourceKind};
use crate::domain::model_provider::{
    ModelProviderCode, ModelSelection, ProviderCatalogModelStatus, ProviderConnectionStatus,
};
use crate::domain::reasoning::ReasoningEffort;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ModelReadinessStatus {
    Ready,
    NoProvider,
    NoAvailableModel,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelReadinessSummary {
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

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSelectOption {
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
