//! Pure in-process heuristic pre-flight token estimator with online provider
//! usage calibration. No external tokenizers or vocabulary files are loaded;
//! provider usage remains authoritative after dispatch.

use std::sync::Arc;

use async_trait::async_trait;
use eliteforge_agent_core as fw;

use crate::domain::agent::{
    AgentModelConfig, AgentModelProtocol, DEFAULT_IMAGE_FALLBACK_TOKENS, EffectiveTool,
    ImageTokenModelFamily, MESSAGE_FRAMING_TOKENS, TOOL_CALL_FRAMING_TOKENS, TokenCalibration,
    estimate_base64_image_tokens, estimate_json_text_tokens, estimate_json_value_tokens,
    estimate_text_tokens,
};

const OMITTED_TOOL_MEDIA_NOTICE_TOKENS: usize = 20;

/// One model binding owns one protocol, image pricing family, and shared
/// per-(session, model) online calibration handle.
pub(crate) struct TronTokenEstimator {
    protocol: AgentModelProtocol,
    image_family: ImageTokenModelFamily,
    supports_image_input: bool,
    calibration: Arc<TokenCalibration>,
}

impl TronTokenEstimator {
    pub(crate) fn new(config: &AgentModelConfig) -> Self {
        Self::with_calibration(config, Arc::new(TokenCalibration::new()))
    }

    pub(crate) fn with_calibration(
        config: &AgentModelConfig,
        calibration: Arc<TokenCalibration>,
    ) -> Self {
        Self {
            protocol: config.protocol,
            image_family: ImageTokenModelFamily::from_model(config.protocol, &config.model_name),
            supports_image_input: config.supports_image_input,
            calibration,
        }
    }

    pub(crate) fn source(_config: &AgentModelConfig) -> String {
        "local_heuristic".into()
    }

    fn json_tokens<T: serde::Serialize>(&self, value: &T) -> Result<usize, fw::ModelError> {
        estimate_json_value_tokens(value).map_err(|e| fw::ModelError::Fatal(e.to_string()))
    }

    fn media_tokens(&self, media: &fw::MediaContent) -> usize {
        match &media.source {
            fw::MediaSource::Base64(data) => {
                estimate_base64_image_tokens(&media.mime_type, data, self.image_family)
            }
            fw::MediaSource::Url(_) => media
                .estimated_tokens
                .unwrap_or(DEFAULT_IMAGE_FALLBACK_TOKENS),
        }
    }

    fn calibrate(&self, raw: usize) -> usize {
        self.calibration.apply(raw)
    }
}

#[async_trait]
impl fw::TokenEstimator for TronTokenEstimator {
    async fn message(
        &self,
        _: &fw::ModelRef,
        message: &fw::Message,
    ) -> Result<usize, fw::ModelError> {
        let native = super::messages::decode(message).map_err(fw::ModelError::Fatal)?;
        let mut raw = MESSAGE_FRAMING_TOKENS;

        if message.role == fw::Role::Tool {
            let text = if message
                .tool_call_id
                .as_deref()
                .is_some_and(|id| !id.starts_with("generated_call_"))
            {
                native.first_tool_output().unwrap_or_default().to_owned()
            } else {
                native.text_content()
            };
            raw = raw
                .saturating_add(
                    message
                        .tool_call_id
                        .as_deref()
                        .map_or(0, estimate_text_tokens),
                )
                .saturating_add(estimate_json_text_tokens(&text));

            let mut tool_media_count = 0usize;
            for block in &message.content.0 {
                if let fw::ContentBlock::Media { media } = block {
                    tool_media_count += 1;
                    if self.supports_image_input {
                        raw = raw.saturating_add(self.media_tokens(media));
                        if let Some(name) = media.name.as_deref().filter(|s| !s.trim().is_empty()) {
                            raw = raw.saturating_add(estimate_text_tokens(name));
                        }
                    }
                }
            }
            if tool_media_count > 0 {
                raw = raw.saturating_add(MESSAGE_FRAMING_TOKENS);
                if self.supports_image_input {
                    raw = raw.saturating_add(8);
                } else {
                    raw = raw.saturating_add(OMITTED_TOOL_MEDIA_NOTICE_TOKENS);
                }
            }
        } else {
            let text = native.plain_text_content();
            raw = raw.saturating_add(estimate_text_tokens(&text));
            if message.role == fw::Role::User {
                for block in &message.content.0 {
                    if let fw::ContentBlock::Media { media } = block {
                        raw = raw.saturating_add(self.media_tokens(media));
                    }
                }
            }
        }

        for call in &message.tool_calls {
            raw = raw
                .saturating_add(TOOL_CALL_FRAMING_TOKENS)
                .saturating_add(estimate_text_tokens(&call.id))
                .saturating_add(estimate_text_tokens(&call.call_name))
                .saturating_add(self.json_tokens(&call.arguments)?);
        }

        // structured/tool_result, annotations and model_context are persistence
        // sidecars. The HTTP bridge sends the decoded content above, and restores
        // Responses continuation separately; serializing those copies counts the
        // same transcript again. Reasoning is also not replayed as prompt text.
        Ok(self.calibrate(raw))
    }

    async fn options(
        &self,
        _: &fw::ModelRef,
        options: &fw::GenerationOptions,
    ) -> Result<usize, fw::ModelError> {
        let raw = options
            .output_schema
            .as_ref()
            .map_or(Ok(0), |schema| self.json_tokens(schema))?;
        Ok(self.calibrate(raw))
    }

    async fn tools(
        &self,
        _: &fw::ModelRef,
        tools: &[fw::ToolDescriptor],
    ) -> Result<usize, fw::ModelError> {
        if tools.is_empty() {
            return Ok(0);
        }
        let native: Vec<_> = tools
            .iter()
            .map(|tool| EffectiveTool {
                tool_name: tool.call_name.clone(),
                domain_code: None,
                description: tool.description.clone(),
                input_schema: tool.input_schema.clone(),
                skill_name: None,
                required_variable_keys: Vec::new(),
            })
            .collect();
        // Count the selected SDK wire format, never unrelated provider formats
        // or internal ToolDescriptor metadata.
        let payload = crate::application::agent::tool_schema_payload(self.protocol, &native);
        let raw = self.json_tokens(&payload)?;
        Ok(self.calibrate(raw))
    }

    async fn request(
        &self,
        model: &fw::ModelRef,
        request: &fw::ChatRequest,
    ) -> Result<usize, fw::ModelError> {
        let mut total = 0usize;
        let max_recent =
            eliteforge_agent_capability_official_local_first::tools::DEFAULT_MAX_RECENT_IMAGES;
        let mut seen_uris = std::collections::HashSet::<String>::new();
        let mut kept_images = 0usize;
        let mut duplicate_or_evicted_savings = 0usize;
        let mut stub_additions = 0usize;

        for message in &request.messages {
            total = total.saturating_add(self.message(model, message).await?);
        }

        if self.supports_image_input {
            for message in request.messages.iter().rev() {
                for block in message.content.0.iter().rev() {
                    let fw::ContentBlock::Media { media } = block else {
                        continue;
                    };
                    if !media
                        .mime_type
                        .trim()
                        .to_ascii_lowercase()
                        .starts_with("image/")
                    {
                        continue;
                    }
                    let img_tokens = self.calibrate(self.media_tokens(media));
                    let is_dup = media
                        .source
                        .deferred_uri()
                        .is_some_and(|uri| !seen_uris.insert(uri.to_owned()));
                    if is_dup || kept_images >= max_recent {
                        duplicate_or_evicted_savings =
                            duplicate_or_evicted_savings.saturating_add(img_tokens);
                        stub_additions = stub_additions.saturating_add(25);
                    } else {
                        kept_images += 1;
                    }
                }
            }
        }

        Ok(total
            .saturating_sub(duplicate_or_evicted_savings)
            .saturating_add(stub_additions)
            .saturating_add(self.tools(model, &request.tools).await?)
            .saturating_add(self.options(model, &request.options).await?))
    }
}
