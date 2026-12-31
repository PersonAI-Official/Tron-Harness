use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{ModelProtocol, ModelType};
use crate::domain::reasoning::ReasoningEffort;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfiguredProviderProtocol {
    OpenAiChatCompletions,
    OpenAiResponses,
    GoogleGemini,
}

impl ConfiguredProviderProtocol {
    pub const fn model_protocol(self) -> ModelProtocol {
        match self {
            Self::OpenAiChatCompletions => ModelProtocol::OpenAiCompatible,
            Self::OpenAiResponses => ModelProtocol::Responses,
            Self::GoogleGemini => ModelProtocol::Gemini,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelInputCapability {
    Text,
    Image,
    Audio,
    Video,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfiguredProviderModelType {
    #[default]
    Text,
    TextEmbedding,
    MultimodalEmbedding,
    TextRerank,
    MultimodalRerank,
    Image,
    Video,
    SpeechSynthesis,
    SpeechRecognition,
    RealtimeSpeech,
}
impl ConfiguredProviderModelType {
    pub const fn model_type(self) -> ModelType {
        match self {
            Self::Text => ModelType::Text,
            Self::TextEmbedding => ModelType::TextEmbedding,
            Self::MultimodalEmbedding => ModelType::MultimodalEmbedding,
            Self::TextRerank => ModelType::TextRerank,
            Self::MultimodalRerank => ModelType::MultimodalRerank,
            Self::Image => ModelType::Image,
            Self::Video => ModelType::Video,
            Self::SpeechSynthesis => ModelType::SpeechSynthesis,
            Self::SpeechRecognition => ModelType::SpeechRecognition,
            Self::RealtimeSpeech => ModelType::RealtimeSpeech,
        }
    }
    pub const fn is_multimodal(self) -> bool {
        matches!(self, Self::MultimodalEmbedding | Self::MultimodalRerank)
    }
    pub const fn is_media(self) -> bool {
        matches!(
            self,
            Self::Image
                | Self::Video
                | Self::SpeechSynthesis
                | Self::SpeechRecognition
                | Self::RealtimeSpeech
        )
    }
    pub fn protocol(self, provider: ConfiguredProviderProtocol) -> Option<ModelProtocol> {
        match self {
            Self::Text => Some(provider.model_protocol()),
            Self::TextEmbedding | Self::MultimodalEmbedding
                if matches!(
                    provider,
                    ConfiguredProviderProtocol::OpenAiChatCompletions
                        | ConfiguredProviderProtocol::OpenAiResponses
                ) =>
            {
                Some(ModelProtocol::OpenAiCompatibleEmbedding)
            }
            Self::TextRerank | Self::MultimodalRerank
                if matches!(
                    provider,
                    ConfiguredProviderProtocol::OpenAiChatCompletions
                        | ConfiguredProviderProtocol::OpenAiResponses
                ) =>
            {
                Some(ModelProtocol::Rerank)
            }
            Self::Image
            | Self::Video
            | Self::SpeechSynthesis
            | Self::SpeechRecognition
            | Self::RealtimeSpeech => Some(provider.model_protocol()),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfiguredProviderModel {
    /// Explicit, versioned identity shared only by equivalent provider bindings.
    #[serde(default)]
    pub logical_model_code: Option<String>,
    #[serde(default)]
    pub model_type: ConfiguredProviderModelType,
    pub model_code: Option<String>,
    pub model_id: String,
    pub name: String,
    #[serde(default)]
    pub dimension: Option<u32>,
    pub context_window_tokens: Option<u32>,
    pub max_output_tokens: Option<u32>,
    pub reasoning: bool,
    /// Reasoning levels this model accepts. Empty inherits the provider default.
    #[serde(default)]
    pub supported_reasoning_efforts: Vec<ReasoningEffort>,
    /// Initial level shown in the composer; `None` lets the provider decide.
    #[serde(default)]
    pub default_reasoning_effort: Option<ReasoningEffort>,
    pub supports_developer_role: bool,
    /// Whether this OpenAI Responses text model supports native `response.steer`
    /// over WebSocket. `None` resolves via `default_supports_response_steer`
    /// (`true` for OpenAI GPT-6+ models under OpenAiResponses, `false` otherwise).
    #[serde(default)]
    pub supports_response_steer: Option<bool>,
    pub input_capabilities: Vec<ModelInputCapability>,
    pub enabled: bool,
}

/// Product-owned connection configuration. Credentials are encrypted before storage
/// and never become part of a public provider or Framework catalog descriptor.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfiguredModelProvider {
    pub provider_id: String,
    #[serde(default)]
    pub provider_type: Option<String>,
    pub display_name: String,
    pub protocol: ConfiguredProviderProtocol,
    pub base_url: String,
    pub encrypted_api_key: String,
    #[serde(default)]
    pub api_key_summary: Option<String>,
    pub request_headers: BTreeMap<String, String>,
    pub enabled: bool,
    /// Default reasoning levels for chat models that do not declare their own.
    #[serde(default)]
    pub default_reasoning_efforts: Vec<ReasoningEffort>,
    /// Optional serialized HTTP request body limit in bytes for this provider.
    /// `None` inherits the host global default (16 MiB).
    #[serde(default)]
    pub max_request_bytes: Option<usize>,
    pub models: Vec<ConfiguredProviderModel>,
    pub created_at: i64,
    pub updated_at: i64,
}

impl ConfiguredModelProvider {
    /// Chat models advertise the levels they declare, falling back to the
    /// provider default. Non-chat and non-reasoning models advertise none.
    pub fn effective_reasoning_efforts(
        &self,
        model: &ConfiguredProviderModel,
    ) -> Vec<ReasoningEffort> {
        if model.model_type != ConfiguredProviderModelType::Text || !model.reasoning {
            return Vec::new();
        }
        let declared = if model.supported_reasoning_efforts.is_empty() {
            &self.default_reasoning_efforts
        } else {
            &model.supported_reasoning_efforts
        };
        ReasoningEffort::normalize(declared)
    }

    pub fn effective_supports_response_steer(&self, model: &ConfiguredProviderModel) -> bool {
        model.supports_response_steer.unwrap_or_else(|| {
            default_supports_response_steer(self.protocol, model.model_type, &model.model_id)
        })
    }
}

pub fn default_supports_response_steer(
    protocol: ConfiguredProviderProtocol,
    model_type: ConfiguredProviderModelType,
    model_id: &str,
) -> bool {
    if protocol != ConfiguredProviderProtocol::OpenAiResponses
        || model_type != ConfiguredProviderModelType::Text
    {
        return false;
    }
    is_openai_gpt6_or_newer(model_id)
}

/// Matches OpenAI GPT-6+ model identifiers such as `gpt-6`, `gpt-6.1`,
/// `gpt-6-mini`, `gpt-6-codex`, `gpt-7`, `openai/gpt-6`, case-insensitively.
pub fn is_openai_gpt6_or_newer(model_id: &str) -> bool {
    let normalized = model_id.trim().to_ascii_lowercase();
    let bare = normalized.strip_prefix("openai/").unwrap_or(&normalized);
    let Some(rest) = bare.strip_prefix("gpt-") else {
        return false;
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return false;
    }
    let next_char = rest.as_bytes().get(digits.len()).copied();
    let valid_boundary = matches!(next_char, None | Some(b'.' | b'-' | b'_'));
    valid_boundary && digits.parse::<u32>().is_ok_and(|major| major >= 6)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfiguredProviderError {
    NotFound,
    AlreadyExists,
    InvalidId,
    InvalidName,
    InvalidUrl,
    InvalidHeaders,
    InvalidModels,
    InvalidModelOwnership,
    Conflict,
    Storage,
}

impl std::fmt::Display for ConfiguredProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotFound => "configured provider not found",
            Self::AlreadyExists => "provider ID already exists",
            Self::InvalidId => "invalid provider ID",
            Self::InvalidName => "invalid provider name",
            Self::InvalidUrl => "invalid provider URL",
            Self::InvalidHeaders => "invalid or reserved request headers",
            Self::InvalidModels => "invalid provider models",
            Self::InvalidModelOwnership => "model does not belong to this provider",
            Self::Conflict => "provider configuration changed; reload before saving",
            Self::Storage => "provider storage failed",
        })
    }
}

impl std::error::Error for ConfiguredProviderError {}
