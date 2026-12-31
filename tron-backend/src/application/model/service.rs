use crate::domain::{
    model::{ModelError, ModelProtocol, ModelType},
    reasoning::ReasoningEffort,
};
use std::sync::Arc;
pub use crate::application::model_provider::ApplicationErrorDescriptor;
mod automatic_routing;
mod provider_models;
mod speech;
mod speech_sessions;
pub use automatic_routing::{AutomaticRouteModel, AutomaticRoutingSettingsError};
pub use speech::SpeechInputError;

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeModelConfig {
    pub route: Option<Box<RuntimeModelRoute>>,
    pub request_headers: std::collections::BTreeMap<String, String>,
    pub model_code: String,
    pub protocol: ModelProtocol,
    pub model_type: ModelType,
    pub base_url: String,
    pub api_path: Option<String>,
    pub api_key: String,
    pub model_name: String,
    pub thinking_enabled: bool,
    pub supports_developer_role: bool,
    pub supports_response_steer: bool,
    pub reasoning_effort: Option<ReasoningEffort>,
    pub responses_stateful_enabled: bool,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u32>,
    pub context_window_tokens: Option<u32>,
    pub top_p: Option<f64>,
    pub max_retries: Option<u32>,
}

impl RuntimeModelConfig {
    /// Disable reasoning/thinking across this config and any attached route candidates.
    pub fn disable_reasoning(&mut self) {
        let disable = |config: &mut RuntimeModelConfig| {
            config.thinking_enabled = false;
            config.reasoning_effort = (config.protocol == ModelProtocol::Responses)
                .then_some(ReasoningEffort::None);
        };
        disable(self);
        if let Some(route) = self.route.as_mut() {
            for candidate in &mut route.candidates {
                disable(&mut candidate.config);
            }
        }
    }
}

/// One immutable, authorized logical-model pool for an auxiliary operation.
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeModelRoute {
    pub model_code: String,
    pub shared_identity: bool,
    pub required_modalities: Vec<eliteforge_agent_core::Modality>,
    pub candidates: Vec<RuntimeModelEndpoint>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeModelEndpoint {
    pub provider_id: String,
    pub model_code: String,
    pub input_modalities: Vec<eliteforge_agent_core::Modality>,
    pub dimension: Option<usize>,
    pub config: RuntimeModelConfig,
}

#[derive(Clone)]
pub struct ModelService {
    providers: crate::application::model_provider::ModelProviderService,
    speech_sessions: speech_sessions::SpeechSessions,
    framework_host: Arc<std::sync::OnceLock<crate::application::agent::FrameworkHost>>,
}
impl ModelService {
    pub fn new(providers: crate::application::model_provider::ModelProviderService) -> Self {
        Self {
            providers,
            speech_sessions: speech_sessions::SpeechSessions::default(),
            framework_host: Arc::new(std::sync::OnceLock::new()),
        }
    }

    pub fn bind_framework_host(&self, host: crate::application::agent::FrameworkHost) {
        let _ = self.framework_host.set(host);
    }

    pub(crate) fn providers(&self) -> &crate::application::model_provider::ModelProviderService {
        &self.providers
    }
}
