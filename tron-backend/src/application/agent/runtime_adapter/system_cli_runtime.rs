//! Product context/result projection for the official external-Agent capability.
use super::{
    AgentInvocationError, AgentRuntime, ModelStreamSink, RuntimeAdapterKey, RuntimeCapabilities,
};
use crate::domain::agent::{AgentRunContext, AgentRunResult, ModelStreamEvent, ModelTokenUsage};
pub use eliteforge_agent_capability_official_local_first::external::ExternalCliKind as SystemAgentCliKind;
use eliteforge_agent_capability_official_local_first::external::{
    ExternalAgentEventKind, ExternalCli, ExternalCliRequest,
};
use std::{future::Future, pin::Pin};
#[derive(Debug, Clone)]
pub struct SystemCliRuntime {
    key: RuntimeAdapterKey,
    capabilities: RuntimeCapabilities,
    command_name: String,
    kind: SystemAgentCliKind,
    working_directory: Option<String>,
    dsh_workspace:
        Option<eliteforge_agent_capability_official_local_first::external::DshWorkspaceOptions>,
    opencode_options:
        Option<eliteforge_agent_capability_official_local_first::external::OpenCodeOptions>,
}
impl SystemCliRuntime {
    pub fn new(
        key: RuntimeAdapterKey,
        capabilities: RuntimeCapabilities,
        kind: SystemAgentCliKind,
        command_name: impl Into<String>,
        working_directory: Option<String>,
    ) -> Self {
        Self {
            key,
            capabilities,
            kind,
            command_name: command_name.into(),
            working_directory,
            dsh_workspace: None,
            opencode_options: None,
        }
    }
    pub(crate) fn with_dsh_workspace(
        mut self,
        workspace: Option<
            eliteforge_agent_capability_official_local_first::external::DshWorkspaceOptions,
        >,
    ) -> Self {
        self.dsh_workspace = workspace;
        self
    }
    pub(crate) fn with_opencode_options(
        mut self,
        options: Option<
            eliteforge_agent_capability_official_local_first::external::OpenCodeOptions,
        >,
    ) -> Self {
        self.opencode_options = options;
        self
    }
    async fn invoke(
        &self,
        context: AgentRunContext,
        sink: Option<ModelStreamSink>,
        observation_sink: Option<
            std::sync::Arc<dyn Fn(crate::domain::agent::ToolObservation) + Send + Sync>,
        >,
    ) -> Result<AgentRunResult, AgentInvocationError> {
        let request = ExternalCliRequest {
            prompt: prompt_from_context(&context),
            model: Some(context.model.model_name.clone()),
            session_id: context.system_agent_session_id.clone(),
        };
        let observations = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed = observations.clone();
        let overflow = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let observed_overflow = overflow.clone();
        let sink = Some(std::sync::Arc::new(
            move |event: eliteforge_agent_capability_official_local_first::external::ExternalAgentEvent| match event.kind
            {
                ExternalAgentEventKind::Text | ExternalAgentEventKind::ReasoningSummary => {
                    if let Some(sink) = &sink {
                        sink(match event.kind {
                            ExternalAgentEventKind::Text => {
                                ModelStreamEvent::text_delta(event.delta)
                            }
                            _ => ModelStreamEvent::reasoning_summary_delta(event.delta),
                        });
                    }
                }
                _ => {
                    let mut observations = observed.lock().unwrap();
                    let output = serde_json::json!({"delta": event.delta, "detail": event.detail})
                        .to_string();
                    if observations.len() >= 1024 || output.len() > 256 * 1024 {
                        observed_overflow.store(true, std::sync::atomic::Ordering::Release);
                    } else {
                        let observation = crate::domain::agent::ToolObservation {
                            tool_name: format!("external_{:?}", event.kind),
                            output,
                        };
                        if let Some(sink) = &observation_sink {
                            sink(observation.clone());
                        }
                        observations.push(observation);
                    }
                }
            },
        )
            as eliteforge_agent_capability_official_local_first::external::ExternalAgentSink);
        let effective_command =
            super::super::system_agent_model_probe::resolve_effective_command(&self.command_name);
        let result = ExternalCli::new(
            self.kind,
            effective_command.as_ref(),
            context
                .execution_scope
                .local_directory
                .clone()
                .or_else(|| self.working_directory.clone()),
        )
        .with_reasoning_effort(
            context
                .model
                .reasoning_effort
                .map(|effort| effort.provider_value().to_owned()),
        )
        .with_dsh_options(eliteforge_agent_capability_official_local_first::external::DshCliOptions {
            reuse_stored_credentials: true,
            provider_profile: Some("desktop".into()),
            workspace: self.dsh_workspace.clone(),
        })
        .with_opencode_options(self.opencode_options.clone().unwrap_or_else(|| {
            eliteforge_agent_capability_official_local_first::external::OpenCodeOptions {
                agent: Some("build".into()),
                ..Default::default()
            }
        }))
        .with_fast_mode(context.system_agent_fast_mode)
        .with_auto_approve(context.tool_execution_mode == crate::domain::agent::ToolExecutionMode::AutoApprove)
        .with_non_interactive(context.messages.iter().any(|message| message.parts.iter().any(|part|
            matches!(part, crate::domain::agent::AgentMessagePart::Context { kind, .. } if kind == "goal_autonomy")
        )))
        .invoke(request, sink)
        .await
        .map_err(|error| match error {
            eliteforge_agent_capability_official_local_first::external::TransportError::PromptRequired => {
                AgentInvocationError::PromptRequired
            }
            eliteforge_agent_capability_official_local_first::external::TransportError::NotStarted(message) => {
                AgentInvocationError::RuntimeNotStarted(message)
            }
            error => AgentInvocationError::RuntimeFailed(error.to_string()),
        })?;
        if overflow.load(std::sync::atomic::Ordering::Acquire) {
            return Err(AgentInvocationError::RuntimeFailed(
                "external observations exceeded bounded capacity".into(),
            ));
        }
        Ok(AgentRunResult {
            run_code: context.run_code,
            conversation_code: context.conversation_code,
            workspace_code: context.workspace_code,
            final_output: result.output,
            final_message_ids: Vec::new(),
            step_count: 1,
            token_usage: result.usage.map(|usage| ModelTokenUsage {
                input_tokens: usage.input_tokens,
                output_tokens: usage.output_tokens,
                total_tokens: usage.total_tokens,
                cached_input_tokens: usage.cached_input_tokens,
                reasoning_tokens: usage.reasoning_tokens,
            }),
            latest_request_estimate: None,
            latest_usage_audit: None,
            system_agent_session_id: result.session_id,
            observations: observations.lock().unwrap().clone(),
            native: None,
            sdk_execution: None,
            effective_model: None,
            artifact_records: Vec::new(),
        })
    }
}
impl AgentRuntime for SystemCliRuntime {
    fn session_scope(&self) -> Option<String> {
        use sha2::{Digest, Sha256};
        let identity =
            serde_json::to_vec(&(self.key.code(), &self.command_name, &self.working_directory))
                .ok()?;
        Some(format!("{:x}", Sha256::digest(identity)))
    }

    fn key(&self) -> RuntimeAdapterKey {
        self.key
    }

    fn configured_working_directory(&self) -> Option<String> {
        self.working_directory.clone()
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        self.capabilities
    }

    fn run_observed<'a>(
        &'a self,
        session: Option<&'a str>,
        mut context: AgentRunContext,
        sink: Option<ModelStreamSink>,
        observations: std::sync::Arc<dyn Fn(crate::domain::agent::ToolObservation) + Send + Sync>,
    ) -> Pin<Box<dyn Future<Output = Result<AgentRunResult, AgentInvocationError>> + Send + 'a>>
    {
        if let Some(session) = session {
            context.system_agent_session_id = Some(session.to_owned());
        }
        Box::pin(async move { self.invoke(context, sink, Some(observations)).await })
    }

    fn start<'a>(
        &'a self,
        context: AgentRunContext,
        sink: Option<ModelStreamSink>,
    ) -> Pin<Box<dyn Future<Output = Result<AgentRunResult, AgentInvocationError>> + Send + 'a>>
    {
        Box::pin(async move { self.invoke(context, sink, None).await })
    }

    fn resume<'a>(
        &'a self,
        session_id: &'a str,
        mut context: AgentRunContext,
        sink: Option<ModelStreamSink>,
    ) -> Pin<Box<dyn Future<Output = Result<AgentRunResult, AgentInvocationError>> + Send + 'a>>
    {
        if !self.capabilities.supports_resume {
            return Box::pin(async move {
                Err(AgentInvocationError::RuntimeFailed(format!(
                    "runtime adapter `{}` does not support resume",
                    self.key.code()
                )))
            });
        }
        context.system_agent_session_id = Some(session_id.to_string());
        Box::pin(async move { self.invoke(context, sink, None).await })
    }

    fn cancel<'a>(
        &'a self,
        run_code: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), AgentInvocationError>> + Send + 'a>> {
        Box::pin(async move {
            Err(AgentInvocationError::RuntimeFailed(format!(
                "runtime adapter `{}` does not support cancel for run `{run_code}`",
                self.key.code()
            )))
        })
    }
}

fn prompt_from_context(context: &AgentRunContext) -> String {
    let prompt = context
        .messages
        .iter()
        .rev()
        .find_map(|message| {
            (message.role == "user")
                .then(|| message.text_content().trim().to_string())
                .filter(|value| !value.is_empty())
        })
        .unwrap_or_else(|| {
            context
                .messages
                .last()
                .map(|message| message.text_content().trim().to_string())
                .unwrap_or_default()
        });
    if prompt.is_empty() {
        return prompt;
    }
    let mut parts = Vec::new();
    if let Some(scope) = crate::application::agent::execution_context_message(
        &context.execution_scope,
        &context.locale,
        &context.time_zone,
        &context.started_at,
    ) {
        parts.push(scope.text_content());
    }
    if let Some(snapshot) = &context.external_topic_snapshot {
        parts.push(snapshot.clone());
    }
    parts.push(prompt);
    parts.join("\n\n")
}
