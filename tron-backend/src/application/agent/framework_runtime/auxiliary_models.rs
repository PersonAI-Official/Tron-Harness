use crate::{
    application::agent::{ModelClient, runtime::CompactionModelInput},
    domain::agent::AgentModelConfig,
};
use eliteforge_agent_core as fw;
use eliteforge_agent_framework as sdk;
use std::sync::Arc;
struct AuxiliaryModel(CompactionModelInput);
#[async_trait::async_trait]
impl fw::ChatModel for AuxiliaryModel {
    async fn generate(
        &self,
        _: &str,
        request: fw::ChatRequest,
        _: &dyn fw::ChatStream,
    ) -> Result<fw::ChatResponse, fw::ModelError> {
        self.0.generate(&request).await
    }
}
struct Selection(fw::ModelRef);

// CLI model identifiers are not HTTP provider models. Use a fresh, isolated
// CLI session for each judgement; never append the evidence to the work session.
struct ExternalGoalModel {
    transport: Arc<dyn crate::application::agent::AgentRuntime>,
    context: crate::domain::agent::AgentRunContext,
}
#[async_trait::async_trait]
impl fw::ChatModel for ExternalGoalModel {
    async fn generate(
        &self,
        _: &str,
        request: fw::ChatRequest,
        _: &dyn fw::ChatStream,
    ) -> Result<fw::ChatResponse, fw::ModelError> {
        let mut context = self.context.clone();
        context.run_code = fw::RunId::new_v4().to_string();
        context.system_agent_session_id = None;
        context.external_topic_snapshot = None;
        context.tool_execution_mode = crate::domain::agent::ToolExecutionMode::AutoApprove;
        let prompt = request
            .messages
            .iter()
            .map(|message| {
                format!(
                    "{:?}:\n{}",
                    message.role,
                    message.content.protocol_text_without_media()
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        let mut message = crate::domain::agent::AgentMessage::user(prompt);
        message.parts.insert(0, crate::domain::agent::AgentMessagePart::Context {
            kind: "goal_autonomy".into(),
            text: "Evaluate only the supplied evidence. Do not execute tools, change files or carry out the objective. Return only the goal decision JSON object, without Markdown.".into(),
            metadata: None,
        });
        context.messages = Arc::new(vec![message]);
        let result = self
            .transport
            .start(context, None)
            .await
            .map_err(|error| fw::ModelError::Fatal(format!("{error:?}")))?;
        let text = result.final_output.trim();
        let json = text
            .strip_prefix("```json")
            .or_else(|| text.strip_prefix("```"))
            .and_then(|text| text.trim().strip_suffix("```"))
            .unwrap_or(text)
            .trim();
        let structured = serde_json::from_str(json)
            .map_err(|error| fw::ModelError::InvalidOutput(error.to_string()))?;
        Ok(fw::ChatResponse {
            content: result.final_output.into(),
            structured: Some(structured),
            usage: result
                .token_usage
                .map_or_else(fw::Usage::default, |usage| fw::Usage {
                    input_tokens: usage.input_tokens.into(),
                    output_tokens: usage.output_tokens.into(),
                }),
            ..Default::default()
        })
    }
}

pub(crate) fn attach_external_goal_model(
    request: &mut fw::RunRequest,
    transport: Arc<dyn crate::application::agent::AgentRuntime>,
    context: crate::domain::agent::AgentRunContext,
) -> Result<(), fw::AgentError> {
    let reference = fw::ModelRef::new("tron.goal-cli", "goal-judge");
    let estimator = Arc::new(super::token_estimation::TronTokenEstimator::new(
        &context.model,
    ));
    let mut descriptor = fw::ModelDescriptor::new("goal-judge");
    descriptor.supports_tools = Some(false);
    let connection = fw::ModelConnection::new(
        &reference.connection,
        Arc::new(ExternalGoalModel { transport, context }),
        vec![descriptor],
    )
    .with_token_estimator(estimator);
    let runtime = sdk::ModelRuntime::new(sdk::ModelRuntimeUpdate::new(
        "tron.goal-cli",
        0,
        vec![connection],
    ))?;
    sdk::ModelExecutionScope::new(runtime, Arc::new(Selection(reference.clone())))?.attach(request);
    request.model = Some(reference);
    Ok(())
}
#[async_trait::async_trait]
impl fw::ModelSelectionStrategy for Selection {
    async fn select(
        &self,
        _: &fw::ModelSelectionContext<'_>,
        _: &fw::ModelCatalog,
    ) -> Result<fw::ModelRef, fw::AgentError> {
        Ok(self.0.clone())
    }
}
pub(crate) fn attach_auxiliary_model(
    request: &mut fw::RunRequest,
    model: &AgentModelConfig,
    client: Arc<dyn ModelClient>,
) -> Result<(), fw::AgentError> {
    let wire = crate::adapters::outbound::model::http_model_client::sdk_config(model)
        .map_err(fw::AgentError::InvalidConfiguration)?;
    let reference = fw::ModelRef::new("tron.auxiliary", &model.model_code);
    let connection = fw::ModelConnection::new(
        &reference.connection,
        Arc::new(AuxiliaryModel(CompactionModelInput::new(
            client,
            model.clone(),
        ))),
        vec![eliteforge_agent_official_plugin_model_http::model_descriptor(&wire)],
    )
    .with_protocol(eliteforge_agent_official_plugin_model_http::model_protocol(
        &wire,
    ))
    .with_token_estimator(Arc::new(super::token_estimation::TronTokenEstimator::new(
        model,
    )));
    let runtime = sdk::ModelRuntime::new(sdk::ModelRuntimeUpdate::new(
        "tron.auxiliary",
        0,
        vec![connection],
    ))?;
    sdk::ModelExecutionScope::new(runtime, Arc::new(Selection(reference.clone())))?.attach(request);
    request.model = Some(reference);
    Ok(())
}
