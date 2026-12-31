use super::super::{ModelStreamSink, TurnStateAdapter, runtime::ReactAgent};
use crate::domain::agent::{
    AgentRunContext, ModelTokenUsage, TokenEstimateSnapshot, TokenUsageAuditSnapshot,
};
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use std::sync::Arc;
use tokio::sync::Mutex;
use tron_i18n::t;

pub(super) struct HostRunState {
    pub context: AgentRunContext,
    /// Product ACL captured before model exposure rewrites `context.tools`.
    pub product_tool_authority: std::collections::BTreeSet<String>,
    pub trusted_prefix: Vec<crate::domain::agent::AgentMessage>,
    /// Actual admitted native IDs for product exposure audits; never an executor.
    pub tool_catalog: std::collections::BTreeMap<String, String>,
    pub pending_tool_bindings: Vec<fw::ToolBinding>,
    pub isolated_packs: std::collections::BTreeSet<String>,
    pub validated_tool_categories: std::collections::HashSet<String>,
    /// Tool invocations whose `agent.tool.started` audit event was already emitted.
    pub started_tool_calls: std::collections::BTreeSet<String>,
    pub error: Option<crate::domain::agent::AgentError>,
    pub final_output: String,
    pub last_tool_failure: Option<String>,
    pub turn: TurnStateAdapter,
    pub usage: Option<ModelTokenUsage>,
    pub estimate: Option<TokenEstimateSnapshot>,
    pub audit: Option<TokenUsageAuditSnapshot>,
    pub last_model_failure: Option<String>,
    pub context_force_compression: bool,
    pub context_auxiliary_calls: Option<(usize, Arc<std::sync::atomic::AtomicUsize>)>,
    pub prepared: Option<crate::application::short_term_memory::PreparedModelContext>,
}

impl HostRunState {
    pub fn new(context: AgentRunContext) -> Self {
        let turn = TurnStateAdapter::new(
            context.model.protocol,
            context.model.responses_stateful_enabled && !context.is_owning_assistant(),
        );
        let trusted_prefix = context
            .messages
            .iter()
            .take_while(|message| super::messages::is_prompt_prefix(message))
            .cloned()
            .collect();
        let product_tool_authority = context
            .authorized_tools()
            .iter()
            .filter(|tool| context.is_tool_authorized(&tool.tool_name))
            .map(|tool| tool.tool_name.clone())
            .collect();
        Self {
            context,
            product_tool_authority,
            trusted_prefix,
            tool_catalog: Default::default(),
            pending_tool_bindings: Vec::new(),
            isolated_packs: Default::default(),
            validated_tool_categories: Default::default(),
            started_tool_calls: Default::default(),
            error: None,
            final_output: String::new(),
            last_tool_failure: None,
            turn,
            usage: None,
            estimate: None,
            audit: None,
            prepared: None,
            last_model_failure: None,
            context_force_compression: false,
            context_auxiliary_calls: None,
        }
    }
}

pub(super) struct HostExecution {
    pub harness: ReactAgent,
    pub state: Arc<Mutex<HostRunState>>,
    pub sink: Option<ModelStreamSink>,
    pub summaries: Arc<dyn eliteforge_agent_official_plugin_storage_local::SummaryStore>,
}

impl HostExecution {
    pub fn from_extensions(extensions: &fw::Extensions) -> Result<Arc<Self>, fw::AgentError> {
        extensions.get::<Self>().ok_or_else(|| {
            fw::AgentError::InvalidConfiguration("Tron execution context is missing".into())
        })
    }
}

/// Restores the model-turn baseline when `TronChatModel::generate` is dropped
/// at an await point by framework soft preemption. Normal completion and error
/// returns disarm the guard so existing recovery behavior stays unchanged.
struct HostRunStateRollbackGuard<'a> {
    state: tokio::sync::MutexGuard<'a, HostRunState>,
    base_messages: Arc<Vec<crate::domain::agent::AgentMessage>>,
    base_prepared: Option<crate::application::short_term_memory::PreparedModelContext>,
    base_turn: TurnStateAdapter,
    armed: bool,
}

impl<'a> HostRunStateRollbackGuard<'a> {
    fn new(
        state: tokio::sync::MutexGuard<'a, HostRunState>,
        base_messages: Arc<Vec<crate::domain::agent::AgentMessage>>,
        base_prepared: Option<crate::application::short_term_memory::PreparedModelContext>,
        base_turn: TurnStateAdapter,
    ) -> Self {
        Self {
            state,
            base_messages,
            base_prepared,
            base_turn,
            armed: true,
        }
    }
}

impl Drop for HostRunStateRollbackGuard<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let state = &mut *self.state;
        state.context.messages = self.base_messages.clone();
        state.prepared = self.base_prepared.take();
        state.turn = self.base_turn.clone();
    }
}

#[path = "native_models.rs"]
mod native;
#[path = "model_retry.rs"]
mod retry;
pub(crate) use native::NativeModelScope;
pub(super) use native::{
    compaction_model_reference, risk_review_model, synchronize_selected_model,
};
pub(super) struct TronChatModel {
    reference: fw::ModelRef,
    config: crate::domain::agent::AgentModelConfig,
    client: Arc<dyn super::super::ModelClient>,
    auxiliary: bool,
    calibration: Arc<crate::domain::agent::TokenCalibration>,
}

#[async_trait]
impl fw::ChatModel for TronChatModel {
    fn on_failure(&self, _: &fw::Extensions, error: &fw::ModelError) {
        self.client.on_model_failure(&self.config, error);
    }
    async fn recover_authentication(
        &self,
        _: &fw::Extensions,
        error: &fw::ModelError,
    ) -> Result<bool, fw::ModelError> {
        self.client
            .recover_authentication(&self.config, error)
            .await
    }

    async fn generate(
        &self,
        model_id: &str,
        request: fw::ChatRequest,
        stream: &dyn fw::ChatStream,
    ) -> Result<fw::ChatResponse, fw::ModelError> {
        if self.auxiliary {
            if model_id != self.config.model_code {
                return Err(fw::ModelError::Fatal(
                    "native model binding identity mismatch".into(),
                ));
            }
            let input = request
                .extensions
                .get::<super::super::runtime::CompactionModelInput>()
                .ok_or_else(|| fw::ModelError::Fatal("compaction input is missing".into()))?;
            return input
                .with_client(self.client.clone())
                .generate(&request)
                .await;
        }
        if let Some(retry_state) = request.extensions.get::<Arc<retry::SessionModelRetry>>() {
            if retry_state.has_backoff()
                && let Some(channel) = request.extensions.get::<fw::NativeSteerChannelService>()
            {
                // A steer arriving during a long retry backoff must not wait
                // behind the sleep: release the attempt owner, clear the
                // pending backoff, and let the framework take over as Steered.
                tokio::select! {
                    biased;
                    _ = channel.0.wait_for_pending() => {
                        channel.0.yield_attempt_to_soft_preempt();
                        retry_state.reset();
                        return Err(fw::ModelError::Indeterminate(
                            "native steer yielded to soft preemption".into(),
                        ));
                    }
                    _ = retry_state.wait() => {}
                }
            } else {
                retry_state.wait().await;
            }
        }
        let host = HostExecution::from_extensions(&request.extensions)
            .map_err(|e| fw::ModelError::Fatal(e.to_string()))?;
        let mut state = host.state.lock().await;
        synchronize_selected_model(
            &mut state,
            &self.reference,
            &request.extensions,
            &request.options,
        )
        .map_err(|e| fw::ModelError::Fatal(e.to_string()))?;
        let harness = host
            .harness
            .framework_with_model_client(self.client.clone());
        let native = request
            .messages
            .iter()
            .map(super::messages::decode)
            .collect::<Result<Vec<_>, _>>()
            .map_err(fw::ModelError::Fatal)?;
        let provider_identity = provider_scope(&state.context)?;
        if let Some(saved) = request
            .messages
            .iter()
            .rev()
            .find_map(|message| message.model_context.as_ref())
        {
            if saved.format == "tron.responses.v2"
                && saved.model == self.reference
                && saved.protocol == native::protocol(&self.config)
                && saved.data.get("providerScope").and_then(|v| v.as_str())
                    == Some(provider_identity.as_str())
            {
                state
                    .turn
                    .restore_checkpoint(&saved.data["continuation"], &native)
                    .map_err(fw::ModelError::Fatal)?;
            } else {
                state.turn = TurnStateAdapter::new(
                    state.context.model.protocol,
                    state.context.model.responses_stateful_enabled,
                );
            }
        }
        state.context.messages = native.into();
        state.context.model.temperature = request.options.temperature;
        state.context.model.top_p = request.options.top_p;
        state.context.model.max_tokens = request.options.max_output_tokens;
        let selected_messages = state.context.messages.clone();
        if let Some(prepared) = &mut state.prepared {
            prepared.messages = selected_messages;
        }
        // The Framework catalog has already applied authorization and exposure.
        // Preserve product policy metadata while using the public descriptor schema.
        let tools = request
            .tools
            .iter()
            .map(|descriptor| {
                super::tools::map_authorized_descriptor(
                    &state.context,
                    descriptor,
                    &request.extensions,
                )
                .map_err(|error| fw::ModelError::Fatal(error.to_string()))
            })
            .collect::<Result<Vec<_>, fw::ModelError>>()?;
        state.context.tools = tools;
        let base_messages = state.context.messages.clone();
        let base_prepared = state.prepared.take();
        let base_turn = state.turn.clone();
        let mut rollback =
            HostRunStateRollbackGuard::new(state, base_messages, base_prepared, base_turn);
        let HostRunState {
            context,
            turn,
            usage,
            estimate,
            audit,
            error: native_error,
            final_output,
            last_tool_failure,
            last_model_failure,
            ..
        } = &mut *rollback.state;
        // Captured before the native turn borrows `context` mutably; run-failure
        // text still follows the session locale.
        let locale = context.locale.clone();
        let mut base_native_messages = request.messages.clone();
        let mut attempt_request = request;
        let mut output_limit_recoveries = 0usize;
        let mut media_stripped_recoveries = 0usize;
        let mut incomplete_stream_recoveries = 0usize;
        let mut empty_final_output_recoveries = 0usize;
        const MAX_OUTPUT_LIMIT_RECOVERIES: usize = 2;
        const MAX_INCOMPLETE_STREAM_RECOVERIES: usize = 2;
        const MAX_EMPTY_FINAL_OUTPUT_RECOVERIES: usize = 1;
        let (response, applied_calibration_bps) = loop {
            let (sender, mut receiver) = tokio::sync::mpsc::channel(1024);
            let overflow = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let callback_overflow = overflow.clone();
            let attempt_visible_emitted = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let callback_visible_emitted = attempt_visible_emitted.clone();
            let sink = host.sink.clone();
            let callback: ModelStreamSink = Arc::new(move |event| {
                if matches!(
                    event.kind,
                    crate::domain::agent::ModelStreamEventKind::Text
                        | crate::domain::agent::ModelStreamEventKind::Reasoning
                        | crate::domain::agent::ModelStreamEventKind::ReasoningSummary
                ) && (event.delta.is_empty()
                    || (event.kind != crate::domain::agent::ModelStreamEventKind::Text
                        && event.delta.trim().is_empty()))
                {
                    return;
                }
                // Raw chain-of-thought is internal evidence: present the reasoning
                // summary to streams, never the raw reasoning itself.
                if matches!(
                    event.kind,
                    crate::domain::agent::ModelStreamEventKind::Reasoning
                        | crate::domain::agent::ModelStreamEventKind::ToolCallDelta
                ) {
                    return;
                }
                // Control events still reach the framework through the mpsc
                // channel, but are never forwarded to the product/host sink as
                // model deltas.
                let host_visible = !matches!(
                    event.kind,
                    crate::domain::agent::ModelStreamEventKind::MessageAbort
                );
                if event.delta.len() > 256 * 1024 || sender.try_send(event.clone()).is_err() {
                    callback_overflow.store(true, std::sync::atomic::Ordering::Release);
                    return;
                }
                callback_visible_emitted.store(true, std::sync::atomic::Ordering::Release);
                if host_visible && let Some(sink) = &sink {
                    sink(event);
                }
            });
            let applied_calibration_bps = self.calibration.factor_bps();
            let attempt_prepared = rollback.base_prepared.clone().map(|mut p| {
                p.messages = context.messages.clone();
                p
            });
            let attempt_result = {
                let invocation = harness.framework_model_turn(
                    context,
                    turn,
                    *usage,
                    Some(callback),
                    attempt_prepared,
                    Some(&attempt_request),
                );
                tokio::pin!(invocation);
                loop {
                    if overflow.load(std::sync::atomic::Ordering::Acquire) {
                        break Err(crate::domain::agent::AgentError::InvalidConfiguration(
                            t!("agent_runtime.model.stream_overflow", locale = &locale)
                                .into_owned(),
                        ));
                    }
                    tokio::select! {
                        biased;
                        event = receiver.recv() => {
                            if let Some(event) = event {
                                emit_model_event(stream, event).await;
                            } else {
                                break invocation.await;
                            }
                        }
                        result = &mut invocation => break result,
                    }
                }
            };
            match attempt_result {
                Ok(ok_response) => {
                    while let Ok(event) = receiver.try_recv() {
                        emit_model_event(stream, event).await;
                    }
                    if overflow.load(std::sync::atomic::Ordering::Acquire) {
                        let message = t!("agent_runtime.model.stream_overflow", locale = &locale)
                            .into_owned();
                        rollback.armed = false;
                        context.messages = rollback.base_messages.clone();
                        *native_error = Some(
                            crate::domain::agent::AgentError::InvalidConfiguration(message.clone()),
                        );
                        *last_model_failure = None;
                        return Err(fw::ModelError::Fatal(message));
                    }
                    let has_confirmed_native_steer = attempt_request
                        .extensions
                        .get::<fw::NativeSteerChannelService>()
                        .is_some_and(|service| service.0.has_confirmed_inputs());
                    let has_pending_live_input = attempt_request
                        .extensions
                        .get::<fw::LiveInputSourceService>()
                        .is_some_and(|source| source.0.has_pending());
                    let is_empty_final =
                        ok_response.0.finish == crate::domain::agent::ModelFinish::Final
                            && ok_response.0.output_text().trim().is_empty()
                            && ok_response.0.output_items.is_empty();
                    if is_empty_final
                        && !attempt_visible_emitted.load(std::sync::atomic::Ordering::Acquire)
                        && !has_confirmed_native_steer
                        && !has_pending_live_input
                        && empty_final_output_recoveries < MAX_EMPTY_FINAL_OUTPUT_RECOVERIES
                    {
                        empty_final_output_recoveries += 1;
                        let has_reasoning = ok_response.0.assistant.parts.iter().any(|part| {
                            matches!(
                                part,
                                crate::domain::agent::AgentMessagePart::Reasoning { .. }
                                    | crate::domain::agent::AgentMessagePart::ReasoningSummary {
                                        ..
                                    }
                            )
                        });
                        tracing::warn!(
                            attempt = empty_final_output_recoveries,
                            max_attempts = MAX_EMPTY_FINAL_OUTPUT_RECOVERIES,
                            has_reasoning,
                            model = %context.model.model_code,
                            "model returned empty final output before visible output; retrying"
                        );
                        context.messages = rollback.base_messages.clone();
                        *turn = rollback.base_turn.clone();
                        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                        continue;
                    }
                    if output_limit_recoveries > 0 {
                        // Strip the transient recovery prompt so conversation history stays clean.
                        let mut clean_messages = rollback.base_messages.as_ref().clone();
                        if ok_response.0.finish == crate::domain::agent::ModelFinish::ToolCalls
                            && !ok_response.0.assistant.parts.is_empty()
                        {
                            clean_messages.extend(ok_response.0.transcript_messages());
                            turn.apply_model_response(&ok_response.0, clean_messages.len());
                        }
                        context.messages = clean_messages.into();
                    }
                    break (ok_response, applied_calibration_bps);
                }
                Err(error) => {
                    while receiver.try_recv().is_ok() {}
                    let message = error.to_string();
                    let classification = match &error {
                        crate::domain::agent::AgentError::ModelFailure(message) => {
                            host.harness.framework_model_error(context, message)
                        }
                        _ => fw::ModelError::Fatal(message.clone()),
                    };
                    // A confirmed native steer already owns this attempt; inner
                    // silent retries would discard the accepted input ordering
                    // and replay a stale request. Fall through to the framework
                    // accepted/soft-steer handling instead.
                    let has_confirmed_native_steer = attempt_request
                        .extensions
                        .get::<fw::NativeSteerChannelService>()
                        .is_some_and(|service| service.0.has_confirmed_inputs());
                    let has_pending_live_input = attempt_request
                        .extensions
                        .get::<fw::LiveInputSourceService>()
                        .is_some_and(|source| source.0.has_pending());
                    if !overflow.load(std::sync::atomic::Ordering::Acquire)
                        && !attempt_visible_emitted.load(std::sync::atomic::Ordering::Acquire)
                        && !has_confirmed_native_steer
                        && !has_pending_live_input
                        && incomplete_stream_recoveries < MAX_INCOMPLETE_STREAM_RECOVERIES
                        && is_retryable_incomplete_stream(&classification)
                    {
                        incomplete_stream_recoveries += 1;
                        let backoff = std::time::Duration::from_secs(
                            1_u64 << incomplete_stream_recoveries.saturating_sub(1),
                        );
                        tracing::warn!(
                            attempt = incomplete_stream_recoveries,
                            max_attempts = MAX_INCOMPLETE_STREAM_RECOVERIES,
                            backoff_seconds = backoff.as_secs(),
                            model = %context.model.model_code,
                            error = %message,
                            "model stream ended without terminal response before visible output; retrying"
                        );
                        context.messages = rollback.base_messages.clone();
                        *turn = rollback.base_turn.clone();
                        tokio::time::sleep(backoff).await;
                        if attempt_request
                            .extensions
                            .get::<fw::NativeSteerChannelService>()
                            .is_some_and(|service| service.0.has_confirmed_inputs())
                            || attempt_request
                                .extensions
                                .get::<fw::LiveInputSourceService>()
                                .is_some_and(|source| source.0.has_pending())
                        {
                            rollback.armed = false;
                            context.messages = rollback.base_messages.clone();
                            *last_model_failure = None;
                            *native_error = None;
                            if let Some(retry_state) = attempt_request
                                .extensions
                                .get::<Arc<retry::SessionModelRetry>>()
                            {
                                retry_state.reset();
                            }
                            return Err(classification);
                        }
                        continue;
                    }
                    if !overflow.load(std::sync::atomic::Ordering::Acquire)
                        && !has_confirmed_native_steer
                        && output_limit_recoveries < MAX_OUTPUT_LIMIT_RECOVERIES
                        && is_output_limit_truncation(&error, &classification)
                    {
                        output_limit_recoveries += 1;
                        tracing::warn!(
                            attempt = output_limit_recoveries,
                            max_attempts = MAX_OUTPUT_LIMIT_RECOVERIES,
                            model = %context.model.model_code,
                            error = %message,
                            "model hit single-step output token limit; discarding truncated output and retrying with split guidance"
                        );
                        let recovery_text = t!(
                            "agent_runtime.model.output_limit_recovery_prompt",
                            locale = &locale
                        )
                        .into_owned();
                        let mut retry_messages = rollback.base_messages.as_ref().clone();
                        retry_messages.push(crate::domain::agent::AgentMessage::user(
                            recovery_text.clone(),
                        ));
                        context.messages = retry_messages.into();
                        let mut retry_native = base_native_messages.clone();
                        retry_native.push(fw::Message::user(recovery_text));
                        attempt_request.messages = retry_native;
                        continue;
                    }
                    if !overflow.load(std::sync::atomic::Ordering::Acquire)
                        && !has_confirmed_native_steer
                        && media_stripped_recoveries == 0
                        && is_media_rejection_error(&error, &classification)
                        && request_has_media(&attempt_request.messages, &context.messages)
                    {
                        media_stripped_recoveries += 1;
                        tracing::warn!(
                            model = %context.model.model_code,
                            error = %message,
                            "model rejected media input; stripping media blocks and retrying turn with text-only notices"
                        );
                        let notice = "model rejected image/media input for this turn; omitted so conversation can continue".to_string();
                        let mut stripped_native = attempt_request.messages.clone();
                        let mut stripped_context = context.messages.as_ref().clone();
                        strip_request_media(&mut stripped_native, &mut stripped_context, &notice);
                        let reset_turn = TurnStateAdapter::new(
                            context.model.protocol,
                            context.model.responses_stateful_enabled
                                && !context.is_owning_assistant(),
                        );
                        *turn = reset_turn.clone();
                        rollback.base_turn = reset_turn;
                        rollback.base_messages = stripped_context.clone().into();
                        base_native_messages = stripped_native.clone();
                        context.messages = stripped_context.into();
                        attempt_request.messages = stripped_native;
                        continue;
                    }
                    rollback.armed = false;
                    context.messages = rollback.base_messages.clone();
                    // When a confirmed native steer or pending host input will
                    // be converted to a soft-steer outcome by the framework,
                    // do not leak the transient provider error into run state.
                    let steer_takes_over = has_confirmed_native_steer
                        || attempt_request
                            .extensions
                            .get::<fw::LiveInputSourceService>()
                            .is_some_and(|source| source.0.has_pending());
                    if steer_takes_over {
                        *last_model_failure = None;
                        *native_error = None;
                    } else {
                        *last_model_failure = match &error {
                            crate::domain::agent::AgentError::ModelFailure(message) => {
                                Some(message.clone())
                            }
                            _ => None,
                        };
                        *native_error = Some(error);
                    }
                    if matches!(&classification, fw::ModelError::Provider(error) if error.category == fw::ProviderErrorCategory::Quota)
                        && let Some(retry) = attempt_request
                            .extensions
                            .get::<Arc<retry::SessionModelRetry>>()
                    {
                        retry.exhaust(&self.reference);
                    }
                    if let Some(retry_state) = attempt_request
                        .extensions
                        .get::<Arc<retry::SessionModelRetry>>()
                    {
                        if steer_takes_over {
                            retry_state.reset();
                        } else if classification.is_transient() {
                            retry_state.failed();
                        }
                    }
                    return Err(classification);
                }
            }
        };
        rollback.armed = false;
        *last_model_failure = None;
        *native_error = None;
        if let Some(retry) = attempt_request
            .extensions
            .get::<Arc<retry::SessionModelRetry>>()
        {
            retry.succeeded();
        }
        let (response, request_estimate, usage_audit, total_usage) = response;
        if !self.auxiliary
            && let Some(provider_usage) = response.token_usage()
        {
            self.calibration.observe(
                request_estimate.estimated_input_tokens as usize,
                applied_calibration_bps,
                provider_usage.input_tokens as usize,
            );
        }
        if let Some(session) = response.system_agent_session_id() {
            context.system_agent_session_id = Some(session.into());
        }
        *usage = total_usage;
        *estimate = Some(request_estimate);
        *audit = Some(usage_audit);
        if response.finish == crate::domain::agent::ModelFinish::Final {
            let text = response.output_text();
            // Segmented responses still need to reach the Framework so it can
            // persist late phase metadata before reporting an incomplete run.
            if text.trim().is_empty() && response.output_items.is_empty() {
                let message = last_tool_failure
                    .as_ref()
                    .map(|failure| {
                        t!(
                            "agent_runtime.model.empty_final_output_with_tool_failure",
                            locale = &locale,
                            failure = failure
                        )
                    })
                    .unwrap_or_else(|| {
                        t!("agent_runtime.model.empty_final_output", locale = &locale).into_owned()
                    });
                *native_error = Some(crate::domain::agent::AgentError::EmptyFinalOutput(
                    message.clone(),
                ));
                rollback.armed = false;
                return Err(fw::ModelError::Fatal(message));
            }
            final_output.push_str(&text);
        }
        let message =
            super::messages::encode(&response.assistant).map_err(fw::ModelError::Fatal)?;
        let has_confirmed_native_steer = attempt_request
            .extensions
            .get::<fw::NativeSteerChannelService>()
            .is_some_and(|service| service.0.has_confirmed_inputs());
        let persisted_messages: std::borrow::Cow<'_, [crate::domain::agent::AgentMessage]> = if matches!(
            response.finish,
            crate::domain::agent::ModelFinish::Final | crate::domain::agent::ModelFinish::Continue
        ) {
            let mut messages = context.messages.as_ref().clone();
            messages.extend(response.transcript_messages());
            // With confirmed native steering the durable transcript gains the
            // user steer inputs between the old and successor segments; this
            // local projection cannot reproduce that ordering for a checkpoint.
            if !has_confirmed_native_steer {
                turn.apply_model_response(&response, messages.len());
            }
            std::borrow::Cow::Owned(messages)
        } else {
            std::borrow::Cow::Borrowed(&context.messages)
        };
        let model_context = if has_confirmed_native_steer {
            // The framework already persisted accepted USER steer messages
            // into the transcript, so this turn's local checkpoint digest is
            // stale. Skip the continuation cache and reset turn state; the next
            // attempt either restores an earlier still-valid checkpoint or
            // replays from scratch.
            *turn = TurnStateAdapter::new(
                context.model.protocol,
                context.model.responses_stateful_enabled && !context.is_owning_assistant(),
            );
            None
        } else {
            let provider_identity = provider_scope(context)?;
            let continuation = turn
                .checkpoint(&persisted_messages)
                .map_err(fw::ModelError::Fatal)?;
            continuation.map(|continuation| fw::ModelMessageContext {
                model: self.reference.clone(),
                protocol: native::protocol(&self.config).into(),
                format: "tron.responses.v2".into(),
                data: serde_json::json!({"providerScope": provider_identity, "continuation": continuation}),
            })
        };
        let metrics = response.token_usage.map(|usage| fw::ProviderMetrics {
            cached_input_tokens: usage.cached_input_tokens.map(u64::from),
            reasoning_tokens: usage.reasoning_tokens.map(u64::from),
        });
        let mut tool_index = 0;
        let output_items = response
            .output_items
            .iter()
            .filter_map(|item| match item {
                crate::domain::agent::ModelOutputItem::Message {
                    output_index,
                    item_id,
                    phase,
                    text,
                } => Some(fw::ModelOutputItem::Message {
                    output_index: *output_index,
                    item_id: item_id.clone(),
                    phase: phase.clone(),
                    content: text.clone().into(),
                }),
                crate::domain::agent::ModelOutputItem::ReasoningSummary { output_index, text } => {
                    Some(fw::ModelOutputItem::ReasoningSummary {
                        output_index: *output_index,
                        text: text.clone(),
                    })
                }
                crate::domain::agent::ModelOutputItem::ToolCall { output_index, .. } => {
                    let call = message.tool_calls.get(tool_index).cloned();
                    tool_index += 1;
                    call.map(|call| fw::ModelOutputItem::ToolCall {
                        output_index: *output_index,
                        call,
                    })
                }
            })
            .collect();
        let segmented_content =
            (!response.output_items.is_empty()).then(|| fw::Content::from(response.output_text()));
        let result = fw::ChatResponse {
            output_items,
            disposition: Some(match response.finish {
                crate::domain::agent::ModelFinish::Final => fw::ModelDisposition::Final,
                crate::domain::agent::ModelFinish::ToolCalls => fw::ModelDisposition::ToolCalls,
                crate::domain::agent::ModelFinish::Continue => fw::ModelDisposition::Continue,
            }),
            public_content: segmented_content.clone().or_else(|| {
                Some(fw::Content(
                    message
                        .content
                        .0
                        .iter()
                        .filter(|block| match block {
                            fw::ContentBlock::Json { value } => {
                                !value.get("tronMessagePart").is_some_and(|part| {
                                    matches!(
                                        part.get("type").and_then(serde_json::Value::as_str),
                                        Some("reasoning" | "reasoningSummary" | "toolCall")
                                    )
                                })
                            }
                            _ => true,
                        })
                        .cloned()
                        .collect(),
                ))
            }),
            reasoning: {
                let text: String = response
                    .assistant
                    .parts
                    .iter()
                    .filter_map(|part| match part {
                        crate::domain::agent::AgentMessagePart::Reasoning { text }
                        | crate::domain::agent::AgentMessagePart::ReasoningSummary { text } => {
                            Some(text.as_str())
                        }
                        _ => None,
                    })
                    .collect();
                (!text.is_empty()).then_some(text)
            },
            content: segmented_content.unwrap_or(message.content),
            structured: None,
            tool_calls: message.tool_calls,
            usage: fw::Usage {
                input_tokens: response.token_usage.unwrap_or_default().input_tokens as u64,
                output_tokens: response.token_usage.unwrap_or_default().output_tokens as u64,
            },
            model_context,
        };
        Ok(match metrics {
            Some(metrics) => result.with_provider_metrics(metrics),
            None => result,
        })
    }
}

async fn emit_model_event(
    stream: &dyn fw::ChatStream,
    event: crate::domain::agent::ModelStreamEvent,
) {
    use crate::domain::agent::ModelStreamEventKind;
    match event.kind {
        ModelStreamEventKind::Text => {
            if let Some(index) = event.output_index {
                stream.message_delta(index, &event.delta).await
            } else {
                stream.text_delta(&event.delta).await
            }
        }
        ModelStreamEventKind::ReasoningSummary => stream.reasoning_delta(&event.delta).await,
        ModelStreamEventKind::Reasoning => {}
        ModelStreamEventKind::MessageStart => {
            if let Some(index) = event.output_index {
                stream.message_start(index, event.phase.as_deref()).await
            }
        }
        ModelStreamEventKind::MessageEnd => {
            if let Some(index) = event.output_index {
                stream
                    .message_end(index, event.phase.as_deref(), &event.delta)
                    .await
            }
        }
        ModelStreamEventKind::MessageAbort => match event.output_index {
            Some(index) => stream.message_abort(index, &event.delta).await,
            None => stream.legacy_message_abort(&event.delta).await,
        },
        ModelStreamEventKind::ToolCallDelta => {}
        ModelStreamEventKind::ToolBoundary => {
            if let Some(index) = event.output_index {
                stream.tool_boundary(index).await
            }
        }
    }
}

fn is_retryable_incomplete_stream(error: &fw::ModelError) -> bool {
    matches!(
        error,
        fw::ModelError::Indeterminate(message)
            if matches!(
                message.as_str(),
                "model stream ended without terminal response"
                    | "model stream completed without output"
                    | "model SSE ended inside a frame"
                    | "model transport ended before a complete response"
            )
    )
}

fn is_output_limit_truncation(
    error: &crate::domain::agent::AgentError,
    classification: &fw::ModelError,
) -> bool {
    if matches!(classification, fw::ModelError::ContextOverflow(_)) {
        return false;
    }
    let crate::domain::agent::AgentError::ModelFailure(raw) = error else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    lower.contains("finish_reason=length")
        || lower.contains("output token limit reached")
        || lower.contains("finish=length")
        || lower.contains("max_output_tokens")
        || lower.contains("stop_reason=max_tokens")
        || lower.contains("\"stop_reason\":\"max_tokens\"")
        || lower.contains("\"finish_reason\":\"length\"")
        || lower.contains("\"finish_reason\":\"max_tokens\"")
}

fn is_media_rejection_error(
    error: &crate::domain::agent::AgentError,
    classification: &fw::ModelError,
) -> bool {
    match classification {
        fw::ModelError::ContextOverflow(_)
        | fw::ModelError::Transient(_)
        | fw::ModelError::Indeterminate(_) => return false,
        fw::ModelError::Provider(details) => {
            if details.category != fw::ProviderErrorCategory::Other
                || !matches!(
                    details.http_status,
                    None | Some(400) | Some(415) | Some(422)
                )
            {
                return false;
            }
        }
        fw::ModelError::Fatal(_) => {}
        _ => return false,
    }
    let crate::domain::agent::AgentError::ModelFailure(raw) = error else {
        return false;
    };
    let lower = raw.to_ascii_lowercase();
    let mentions_media = [
        "image",
        "input_image",
        "image_url",
        "multimodal",
        "vision",
        "media",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    let mentions_rejection = [
        "invalid",
        "parameter",
        "unsupported",
        "dimension",
        "width",
        "height",
        "aspect",
        "pixel",
        "format",
        "decode",
        "corrupt",
        "larger than",
        "must be",
        "too small",
        "too large",
        "exceed",
        "cannot process",
        "could not process",
        "unable to process",
        "400",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    mentions_media && mentions_rejection
}

fn request_has_media(
    native_messages: &[fw::Message],
    context_messages: &[crate::domain::agent::AgentMessage],
) -> bool {
    if native_messages.iter().any(|message| {
        message
            .content
            .0
            .iter()
            .any(|block| matches!(block, fw::ContentBlock::Media { .. }))
    }) {
        return true;
    }
    context_messages.iter().any(|message| {
        message.has_image_parts()
            || message.parts.iter().any(|part| {
                matches!(
                    part,
                    crate::domain::agent::AgentMessagePart::ToolResult {
                        metadata: Some(metadata),
                        ..
                    } if metadata.get("frameworkNativeContent").is_some_and(|content| {
                        serde_json::from_value::<fw::Content>(content.clone()).is_ok_and(|c| {
                            c.0.iter()
                                .any(|block| matches!(block, fw::ContentBlock::Media { .. }))
                        })
                    })
                )
            })
    })
}

fn strip_request_media(
    native_messages: &mut [fw::Message],
    context_messages: &mut [crate::domain::agent::AgentMessage],
    notice: &str,
) {
    for message in native_messages {
        for block in &mut message.content.0 {
            if let fw::ContentBlock::Media { media } = block {
                let text = match media
                    .name
                    .as_deref()
                    .map(str::trim)
                    .filter(|n| !n.is_empty())
                {
                    Some(name) => format!("[Media omitted ({name}): {notice}]"),
                    None => format!("[Media omitted: {notice}]"),
                };
                *block = fw::ContentBlock::Text { text };
            }
        }
    }
    for message in context_messages {
        let image_notice = format!("[Image omitted: {notice}]");
        message.strip_images_with_notice(&image_notice);
        if message.role != "tool" {
            continue;
        }
        for part in &mut message.parts {
            if let crate::domain::agent::AgentMessagePart::ToolResult {
                output,
                metadata: Some(metadata),
                ..
            } = part
                && let Some(content_val) = metadata.get_mut("frameworkNativeContent")
                && let Ok(mut native_content) =
                    serde_json::from_value::<fw::Content>(content_val.clone())
            {
                let mut changed = false;
                for block in &mut native_content.0 {
                    if let fw::ContentBlock::Media { media } = block {
                        let text = match media
                            .name
                            .as_deref()
                            .map(str::trim)
                            .filter(|n| !n.is_empty())
                        {
                            Some(name) => format!("[Media omitted ({name}): {notice}]"),
                            None => format!("[Media omitted: {notice}]"),
                        };
                        *block = fw::ContentBlock::Text { text };
                        changed = true;
                    }
                }
                if changed {
                    *output = native_content.protocol_text_without_media();
                    if let Ok(updated) = serde_json::to_value(&native_content) {
                        *content_val = updated;
                    }
                }
            }
        }
    }
}

fn provider_scope(
    context: &crate::domain::agent::AgentRunContext,
) -> Result<String, fw::ModelError> {
    use sha2::{Digest, Sha256};
    let model = &context.model;
    let identity = serde_json::to_vec(&(
        &context.user_code,
        &context.workspace_code,
        &model.api_key,
        &model.model_code,
        &model.model_name,
        &model.base_url,
        &model.api_path,
        model.protocol,
    ))
    .map_err(|e| fw::ModelError::Fatal(e.to_string()))?;
    Ok(format!("{:x}", Sha256::digest(identity)))
}

#[cfg(test)]
mod incomplete_stream_tests {
    use super::*;

    #[test]
    fn allowlists_only_unterminated_empty_and_incomplete_frame_streams() {
        for message in [
            "model stream ended without terminal response",
            "model stream completed without output",
            "model SSE ended inside a frame",
            "model transport ended before a complete response",
        ] {
            assert!(
                is_retryable_incomplete_stream(&fw::ModelError::Indeterminate(message.into())),
                "expected retryable: {message}"
            );
        }
        assert!(!is_retryable_incomplete_stream(
            &fw::ModelError::Indeterminate("responses websocket stream ended after streamed output".into())
        ));
        assert!(!is_retryable_incomplete_stream(
            &fw::ModelError::Indeterminate("other unknown error".into())
        ));
        assert!(!is_retryable_incomplete_stream(&fw::ModelError::Fatal(
            "model stream ended without terminal response".into()
        )));
    }
}
