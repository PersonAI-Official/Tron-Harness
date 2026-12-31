use super::*;

impl ModelProviderService {
    pub fn embedding_batch_input_limit(&self, model: &str) -> Result<Option<usize>, ModelError> {
        if !model.starts_with(PERSON_AI_EMBEDDING_PREFIX) {
            return Ok(None);
        }
        use eliteforge_agent_capability_official_personai::{
            PersonAiEmbeddingKind, personai_embedding_batch_limit,
        };
        Ok(Some(personai_embedding_batch_limit(
            if self.embedding_accepts_images(model)? {
                PersonAiEmbeddingKind::Multimodal
            } else {
                PersonAiEmbeddingKind::Text
            },
        )))
    }

    pub async fn auto_vision_runtime_model_config(
        &self,
        workspace: &str,
    ) -> Result<Option<RuntimeModelConfig>, ModelError> {
        if !self.is_personai_pack_active() {
            return Ok(None);
        }
        let before = self
            .sdk_model_authorization_scope()
            .map_err(|e| ModelError::RuntimeResolutionFailed(e.to_string()))?;
        let credentials = self
            .active_credentials(ModelProviderCode::PersonAi)
            .await
            .map_err(runtime_resolution_error)?;
        let client = crab_serverapi::gateway::ChatCompletionsClient::new(
            credentials.server_base_url.clone(),
        )
        .map_err(|e| ModelError::RuntimeResolutionFailed(e.to_string()))?;
        let mut candidates = client
            .list_models(
                &credentials.context(),
                Some(QualityType::High),
                Some(true),
                None,
            )
            .await
            .map_err(|e| ModelError::RuntimeResolutionFailed(e.to_string()))?;
        candidates.retain(|model| model.image_understanding == Some(true));
        candidates.sort_by(|a, b| a.model_code.cmp(&b.model_code));
        let after = self
            .sdk_model_authorization_scope()
            .map_err(|e| ModelError::RuntimeResolutionFailed(e.to_string()))?;
        if before != after {
            return Err(ModelError::RuntimeResolutionFailed(
                "image description account changed during resolution".into(),
            ));
        }
        let Some(candidate) = candidates.first() else {
            return Ok(None);
        };
        let code = match candidate
            .provider_code
            .as_deref()
            .filter(|code| !code.is_empty())
        {
            Some(provider) => format!("{provider}/{}", candidate.model_code),
            None => candidate.model_code.clone(),
        };
        self.vision_runtime_model_config(
            workspace,
            &person_ai_fixed_runtime_code(ProviderModelQuality::High, &code),
        )
    }

    pub fn vision_cache_identity(&self) -> Result<Option<String>, ModelError> {
        // Stable account identity across process restarts; never hash or persist credentials.
        self.connection.call(
            move |connection| {
                let row = read_connection(connection, ModelProviderCode::PersonAi)
                    .map_err(|_| ModelError::StorageFailure)?
                    .ok_or(ModelError::StorageFailure)?;
                let account = row
                    .person_ai_user_id
                    .filter(|id| !id.trim().is_empty())
                    .ok_or(ModelError::StorageFailure)?;
                let identity = serde_json::to_vec(&(
                    row.provider_code.storage_value(),
                    account,
                    row.server_base_url,
                ))
                .map_err(|_| ModelError::StorageFailure)?;
                use sha2::{Digest, Sha256};
                Ok(Some(format!("{:x}", Sha256::digest(identity))))
            },
            || ModelError::StorageFailure,
        )
    }

    pub fn vision_runtime_model_config(
        &self,
        workspace: &str,
        model: &str,
    ) -> Result<Option<RuntimeModelConfig>, ModelError> {
        if !self.is_personai_pack_active() {
            return Ok(None);
        }
        // A concrete High-quality model makes description cache lineage stable. No silent Auto fallback.
        if !model.starts_with("PERSON_AI:FIXED:High:") {
            return Ok(None);
        }
        let code = model
            .strip_prefix("PERSON_AI:FIXED:High:")
            .expect("validated prefix");
        self.resolve_chat_selection(
            workspace,
            Some(&ModelSelection::person_ai_fixed(
                code,
                ProviderModelQuality::High,
            )),
            None,
            None,
        )
        .map(|config| config.map(runtime_config_from_agent))
        .map_err(runtime_resolution_error)
    }
}

fn runtime_resolution_error(error: ModelProviderError) -> ModelError {
    match error {
        ModelProviderError::Storage => ModelError::StorageFailure,
        error => ModelError::RuntimeResolutionFailed(error.to_string()),
    }
}

pub(super) fn person_ai_tags_support_image(tags: &[String]) -> bool {
    tags.is_empty()
        || tags.iter().any(|tag| {
            matches!(
                tag.trim().to_ascii_lowercase().as_str(),
                "visual_understanding"
                    | "omni"
                    | "image_understanding"
                    | "vision"
                    | "multimodal"
            )
        })
}

pub(super) fn person_ai_agent_config(
    runtime_model_code: impl Into<String>,
    model_name: impl Into<String>,
    context_window_tokens: Option<u32>,
    reasoning_effort: Option<crate::domain::reasoning::ReasoningEffort>,
    protocol: AgentModelProtocol,
    supports_image_input: bool,
) -> AgentModelConfig {
    AgentModelConfig {
        model_code: runtime_model_code.into(),
        protocol,
        base_url: "https://person-ai.invalid".into(),
        api_path: Some(
            match protocol {
                AgentModelProtocol::Responses => "responses",
                AgentModelProtocol::ChatCompletions => "chat/completions",
                AgentModelProtocol::Embeddings => "embeddings",
                AgentModelProtocol::Gemini => {
                    unreachable!("PersonAI exposes only OpenAI-compatible protocols")
                }
            }
            .into(),
        ),
        api_key: String::new(),
        request_headers: Default::default(),
        model_name: model_name.into(),
        thinking_enabled: reasoning_effort.is_some(),
        supports_developer_role: false,
        supports_response_steer: false,
        supports_image_input,
        reasoning_effort,
        responses_stateful_enabled: false,
        temperature: None,
        max_tokens: None,
        context_window_tokens,
        top_p: None,
        max_retries: Some(0),
        max_request_bytes: None,
    }
}

pub(super) fn preferred_protocol(protocols: &[AgentModelProtocol]) -> AgentModelProtocol {
    if protocols.contains(&AgentModelProtocol::Responses) {
        AgentModelProtocol::Responses
    } else {
        AgentModelProtocol::ChatCompletions
    }
}

pub(super) fn person_ai_fixed_runtime_code(
    quality_type: ProviderModelQuality,
    model_code: &str,
) -> String {
    format!(
        "PERSON_AI:FIXED:{}:{model_code}",
        quality_type.storage_value(),
    )
}

pub(super) fn person_ai_runtime_quality(config: &AgentModelConfig) -> Option<ProviderModelQuality> {
    if config.model_code == "PERSON_AI:ROUTE:ChatAuto" {
        return Some(ProviderModelQuality::High);
    }
    let encoded = config.model_code.strip_prefix("PERSON_AI:FIXED:")?;
    let (quality, _) = encoded.split_once(':')?;
    ProviderModelQuality::from_storage(quality)
}

pub(super) fn require_high_chat_quality(
    quality: Option<ProviderModelQuality>,
) -> Result<(), ModelProviderError> {
    if quality == Some(ProviderModelQuality::High) {
        return Ok(());
    }
    Err(ModelProviderError::InvalidSelection(
        tron_i18n::Message::new("tron.model_provider.high_quality_chat_required"),
    ))
}

pub(super) fn runtime_config_from_agent(config: AgentModelConfig) -> RuntimeModelConfig {
    RuntimeModelConfig {
        route: None,
        model_code: config.model_code,
        protocol: match config.protocol {
            AgentModelProtocol::Responses => ModelProtocol::Responses,
            AgentModelProtocol::ChatCompletions => ModelProtocol::OpenAiCompatible,
            AgentModelProtocol::Embeddings => ModelProtocol::OpenAiCompatibleEmbedding,
            AgentModelProtocol::Gemini => ModelProtocol::Gemini,
        },
        model_type: ModelType::Text,
        base_url: config.base_url,
        api_path: config.api_path,
        api_key: config.api_key,
        request_headers: config.request_headers,
        model_name: config.model_name,
        thinking_enabled: config.thinking_enabled,
        supports_developer_role: config.supports_developer_role,
        supports_response_steer: config.supports_response_steer,
        reasoning_effort: config.reasoning_effort,
        responses_stateful_enabled: config.responses_stateful_enabled,
        temperature: config.temperature,
        max_tokens: config.max_tokens,
        context_window_tokens: config.context_window_tokens,
        top_p: config.top_p,
        max_retries: config.max_retries,
    }
}
