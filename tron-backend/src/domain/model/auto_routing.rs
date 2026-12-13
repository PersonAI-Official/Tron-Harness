use super::ModelType;
use serde::{Deserialize, Serialize};

pub(crate) const DEFAULT_EMBEDDING_DIMENSION: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoRouterKind {
    Chat,
    TextGeneration,
    Embedding,
    Rerank,
    SpeechRecognition,
    Realtime,
    ImageGeneration,
}
impl AutoRouterKind {
    pub const ALL: [Self; 7] = [
        Self::Chat,
        Self::TextGeneration,
        Self::Embedding,
        Self::Rerank,
        Self::SpeechRecognition,
        Self::Realtime,
        Self::ImageGeneration,
    ];
    pub fn code(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::TextGeneration => "TextGeneration",
            Self::Embedding => "Embedding",
            Self::Rerank => "Rerank",
            Self::SpeechRecognition => "SpeechRecognition",
            Self::Realtime => "Realtime",
            Self::ImageGeneration => "ImageGeneration",
        }
    }
    pub fn model_type(self) -> ModelType {
        match self {
            Self::Chat | Self::TextGeneration => ModelType::Text,
            Self::Embedding => ModelType::TextEmbedding,
            Self::Rerank => ModelType::TextRerank,
            Self::SpeechRecognition => ModelType::SpeechRecognition,
            Self::Realtime => ModelType::RealtimeSpeech,
            Self::ImageGeneration => ModelType::Image,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoRouteSourceMode {
    #[default]
    AllProviders,
    SelectedProviders,
    SelectedModels,
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoRouteSources {
    pub mode: AutoRouteSourceMode,
    pub provider_ids: Vec<String>,
    pub model_codes: Vec<String>,
}
impl AutoRouteSources {
    pub fn allows(&self, provider: &str, model: &str) -> bool {
        match self.mode {
            AutoRouteSourceMode::AllProviders => true,
            AutoRouteSourceMode::SelectedProviders => {
                self.provider_ids.iter().any(|p| p == provider)
            }
            AutoRouteSourceMode::SelectedModels => self.model_codes.iter().any(|m| m == model),
        }
    }
    pub fn valid(&self) -> bool {
        self.provider_ids.len() <= 256
            && self.model_codes.len() <= 4096
            && self
                .provider_ids
                .iter()
                .chain(&self.model_codes)
                .all(|s| !s.trim().is_empty() && s.len() <= 512)
            && match self.mode {
                AutoRouteSourceMode::AllProviders => {
                    self.provider_ids.is_empty() && self.model_codes.is_empty()
                }
                AutoRouteSourceMode::SelectedProviders => self.model_codes.is_empty(),
                AutoRouteSourceMode::SelectedModels => self.provider_ids.is_empty(),
            }
    }
}
