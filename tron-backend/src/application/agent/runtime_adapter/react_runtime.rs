use std::{future::Future, pin::Pin, sync::Arc};

use crate::{
    application::short_term_memory::ShortTermMemoryService,
    domain::agent::{AgentError, AgentRunContext, AgentRunResult, ToolRegistry},
    shared::event_bus::EventBusHandle,
};

use super::super::ReactAgentBuilder;
use super::{
    ActiveRunRegistry, AgentInvocationError, AgentRuntime, ModelClient, ModelStreamSink,
    RuntimeAdapterKey, RuntimeCapabilities,
};

#[derive(Clone)]
pub(super) struct ReactRuntime {
    key: RuntimeAdapterKey,
    capabilities: RuntimeCapabilities,
    framework_host: Option<super::super::FrameworkHost>,
    model_client: Arc<dyn ModelClient>,
    tool_registry: Arc<ToolRegistry>,
    event_bus: EventBusHandle,
    short_term_memory: Option<ShortTermMemoryService>,
    directory_inspector:
        Option<Arc<dyn crate::application::project::ApplicationDirectoryInspector>>,
    active_runs: ActiveRunRegistry,
    auto_model_router: Option<crate::application::model_router::AgentModelRouter>,
}

/// Dependencies resolved by the runtime adapter registry for a React runtime.
pub(super) struct ReactRuntimeParts {
    pub(super) key: RuntimeAdapterKey,
    pub(super) capabilities: RuntimeCapabilities,
    pub(super) framework_host: Option<super::super::FrameworkHost>,
    pub(super) model_client: Arc<dyn ModelClient>,
    pub(super) tool_registry: Arc<ToolRegistry>,
    pub(super) event_bus: EventBusHandle,
    pub(super) short_term_memory: Option<ShortTermMemoryService>,
    pub(super) active_runs: ActiveRunRegistry,
    pub(super) auto_model_router: Option<crate::application::model_router::AgentModelRouter>,
    pub(super) directory_inspector:
        Option<Arc<dyn crate::application::project::ApplicationDirectoryInspector>>,
}

impl ReactRuntime {
    pub(super) fn new(parts: ReactRuntimeParts) -> Self {
        Self {
            key: parts.key,
            capabilities: parts.capabilities,
            framework_host: parts.framework_host,
            model_client: parts.model_client,
            tool_registry: parts.tool_registry,
            event_bus: parts.event_bus,
            short_term_memory: parts.short_term_memory,
            active_runs: parts.active_runs,
            auto_model_router: parts.auto_model_router,
            directory_inspector: parts.directory_inspector,
        }
    }

    fn run<'a>(
        &'a self,
        context: AgentRunContext,
        sink: Option<ModelStreamSink>,
    ) -> Pin<Box<dyn Future<Output = Result<AgentRunResult, AgentInvocationError>> + Send + 'a>>
    {
        Box::pin(async move {
            let steer_control = context
                .conversation_code
                .as_deref()
                .and_then(|session_code| {
                    self.active_runs
                        .control(session_code, &context.run_code)
                        .ok()
                });
            if let Some(control) = steer_control.as_ref() {
                control.set_execution_mode(context.tool_execution_mode);
            }
            let agent = ReactAgentBuilder::new(
                self.model_client.clone(),
                self.tool_registry.clone(),
                self.event_bus.clone(),
            )
            .with_framework_host(self.framework_host.clone())
            .with_directory_inspector(self.directory_inspector.clone())
            .with_short_term_memory(self.short_term_memory.clone())
            .with_auto_model_router(self.auto_model_router.clone())
            .build()
            .map_err(map_agent_error)?;
            let result = match sink {
                Some(sink) => {
                    agent
                        .run_stream_with_control(context, sink, steer_control)
                        .await
                }
                None => agent.run_with_control(context, steer_control).await,
            };
            result.map_err(map_agent_error)
        })
    }
}

impl AgentRuntime for ReactRuntime {
    fn owns_native_lifecycle(&self) -> bool {
        true
    }
    fn key(&self) -> RuntimeAdapterKey {
        self.key
    }

    fn capabilities(&self) -> RuntimeCapabilities {
        self.capabilities
    }

    fn start<'a>(
        &'a self,
        context: AgentRunContext,
        sink: Option<ModelStreamSink>,
    ) -> Pin<Box<dyn Future<Output = Result<AgentRunResult, AgentInvocationError>> + Send + 'a>>
    {
        self.run(context, sink)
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
        self.run(context, sink)
    }

    fn cancel<'a>(
        &'a self,
        run_code: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<(), AgentInvocationError>> + Send + 'a>> {
        Box::pin(async move {
            match &self.framework_host {
                Some(host) => host.cancel_run(run_code).map_err(map_agent_error),
                None => Err(AgentInvocationError::RuntimeFailed(
                    "Framework host is missing".into(),
                )),
            }
        })
    }
}

#[allow(unreachable_patterns)] // Keeps the adapter forward-compatible with new Framework error variants.
fn map_agent_error(error: AgentError) -> AgentInvocationError {
    match error {
        AgentError::SessionBusy(session) => AgentInvocationError::SessionBusy(session),
        AgentError::Cancelled => AgentInvocationError::RunStopped,
        AgentError::ModelFailure(message) => AgentInvocationError::ModelFailed(message),
        AgentError::ToolFailure(message)
        | AgentError::MissingTool(message)
        | AgentError::UnauthorizedTool(message) => AgentInvocationError::ToolFailed(message),
        AgentError::EmptyFinalOutput(message) => AgentInvocationError::EmptyFinalOutput(message),
        AgentError::MaxStepsExceeded => AgentInvocationError::MaxStepsExceeded,
        AgentError::MaxToolCallsExceeded => AgentInvocationError::MaxToolCallsExceeded,
        AgentError::InvalidConfiguration(message) | AgentError::EventPublishFailed(message) => {
            AgentInvocationError::RuntimeFailed(message)
        }
        AgentError::AwaitingUserInput => AgentInvocationError::RuntimeFailed(
            "agent unexpectedly returned an awaiting-user-input error".into(),
        ),
        _ => AgentInvocationError::RuntimeFailed(error.to_string()),
    }
}
