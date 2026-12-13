//! External execution admission and host-owned session persistence.
use super::super::external_handoff;
use super::FrameworkHost;
use crate::{
    application::agent::ModelStreamSink,
    domain::agent::{AgentRunContext, AgentRunResult},
};
use eliteforge_agent_core as fw;
use eliteforge_agent_official_plugin_goal::GoalFrameworkExt;

use std::{fs, sync::Arc, time::Duration};
impl FrameworkHost {
    pub(crate) async fn run_external(
        &self,
        transport: Arc<dyn crate::application::agent::AgentRuntime>,
        mut context: AgentRunContext,
        sink: Option<ModelStreamSink>,
        resume: bool,
    ) -> Result<AgentRunResult, crate::application::agent::AgentInvocationError> {
        use crate::application::agent::AgentInvocationError;
        if context.execution_scope.local_directory.is_none() {
            context.execution_scope.local_directory = transport.configured_working_directory();
        }
        self.prepare_working_directory(&mut context)
            .map_err(AgentInvocationError::RuntimeNotStarted)?;
        crate::application::agent::execution_context::sync_execution_context(&mut context);
        let registration = self
            .reserve_native(&context.run_code)
            .map_err(|error| match error {
                crate::domain::agent::AgentError::SessionBusy(session) => {
                    AgentInvocationError::SessionBusy(session)
                }
                _ => AgentInvocationError::RuntimeFailed(error.to_string()),
            })?;
        let mut caller = super::host_run::CancelOnDrop {
            host: self.clone(),
            key: Some(context.run_code.clone()),
        };
        let host = self.clone();
        let parent = eliteforge_agent_framework::current_continuation_parent();
        let result = crate::app::telemetry::spawn_traced(async move {
            let execution = host.run_external_inner(transport, context, sink, resume, registration);
            if let Some(parent) = parent {
                eliteforge_agent_framework::with_continuation_parent(&parent, execution).await
            } else {
                execution.await
            }
        })
        .await
        .map_err(|error| {
            AgentInvocationError::RuntimeFailed(format!("external native owner failed: {error}"))
        })?;
        caller.key.take();
        result
    }
    async fn run_external_inner(
        &self,
        transport: Arc<dyn crate::application::agent::AgentRuntime>,
        context: AgentRunContext,
        sink: Option<ModelStreamSink>,
        resume: bool,
        registration: super::host_control::NativeRegistration,
    ) -> Result<AgentRunResult, crate::application::agent::AgentInvocationError> {
        use crate::application::agent::AgentInvocationError;
        let map = |error: fw::AgentError| match error.primary() {
            fw::AgentError::SessionBusy(session) => {
                AgentInvocationError::SessionBusy(session.clone())
            }
            fw::AgentError::Cancelled => AgentInvocationError::RunStopped,
            _ => AgentInvocationError::RuntimeFailed(error.to_string()),
        };
        let admission = self.0.config_lock.lock().await;
        let _runtime_lease = self.0.runtime_access.read().await;
        registration
            .ensure_active()
            .map_err(|_| AgentInvocationError::RunStopped)?;
        self.ensure_open()
            .map_err(AgentInvocationError::RuntimeFailed)?;
        crate::adapters::outbound::persistence::sqlite::SqliteChatRepository::ensure_run_session(
            self, &context,
        )
        .await
        .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
        let (packs, extensions) = self.capability_state();
        if !packs
            .get("framework.external-agent")
            .copied()
            .unwrap_or(true)
            || !extensions.get("runtime").copied().unwrap_or(true)
        {
            return Err(AgentInvocationError::RuntimeFailed(
                "external runtime is disabled".into(),
            ));
        }
        if let Some(parent) = self.0.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?;
        }
        self.prepare_artifacts()
            .map_err(AgentInvocationError::RuntimeFailed)?;
        let agent = self
            .0
            .external_agent
            .get_or_try_init(|| async { self.build_driver(true).await })
            .await
            .map_err(map)?;
        if let Some(parent) = self.0.path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| AgentInvocationError::RuntimeFailed(e.to_string()))?;
        }
        let store = self
            .framework()
            .await
            .map_err(map)?
            .services()
            .map_err(map)?
            .get::<fw::ConversationStoreService>()
            .ok_or_else(|| {
                AgentInvocationError::RuntimeFailed(
                    "Framework conversation storage is missing".into(),
                )
            })?
            .0
            .clone();
        let session = context
            .conversation_code
            .clone()
            .unwrap_or_else(|| context.run_code.clone());
        self.restore_legacy_external_transcript(&session)
            .await
            .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?;
        let input = context
            .messages
            .iter()
            .rfind(|message| message.role == "user")
            .ok_or(AgentInvocationError::PromptRequired)?;
        let user_text = input.plain_text_content();
        let answers = super::host_interactions::answers_from_parts(&input.parts)
            .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?;
        let input = super::super::messages::encode(input)
            .map_err(AgentInvocationError::RuntimeFailed)?
            .content;
        let mut request = fw::RunRequest::new(&session, input).with_locale(context.locale.as_str());
        request.annotations = context
            .short_term_memory
            .as_ref()
            .and_then(|input| input.input_metadata.as_ref())
            .and_then(|metadata| metadata.get("annotations"))
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| AgentInvocationError::RuntimeFailed("invalid annotations".into()))?
            .unwrap_or_default();
        request.run_id = Some(fw::RunId::parse_str(&context.run_code).map_err(|e| {
            AgentInvocationError::RuntimeFailed(format!("invalid native run identity: {e}"))
        })?);
        let framework = self.framework().await.map_err(map)?;
        request.goal_id = framework
            .goals()
            .map_err(map)?
            .active(&session)
            .await
            .map_err(|e| map(e.into()))?
            .map(|g| g.id);
        if request.goal_id.is_some() {
            request.extensions.insert(fw::NonInteractive);
        }
        self.shared_database()
            .await
            .map_err(|e| map(e.into()))?
            .transaction(async {
                super::host_interactions::apply_answers(&agent, &session, &answers, &mut request)
                    .await
                    .map_err(|e| fw::StateError::Backend(e.to_string()))
            })
            .await
            .map_err(|e| map(e.into()))?;
        request.limits.max_steps = super::runtime_count_limit(context.limits.max_steps);
        request.limits.max_tool_calls = super::runtime_count_limit(context.limits.max_tool_calls);
        request.limits.max_model_calls_per_step = Some(1);
        request.limits.max_model_retries = 0;
        request.limits.max_context_tokens =
            context.model.context_window_tokens.unwrap_or(128_000) as usize;
        request.limits.max_model_output_tokens = context
            .model
            .max_tokens
            .filter(|value| *value > 0)
            .unwrap_or_else(|| self.invocation_config().default_output_tokens);
        let invocation = self.invocation_config().external_agent;
        request.limits.model_timeout = Duration::from_secs(invocation.call_timeout_seconds);
        request.limits.run_timeout = Duration::from_secs(invocation.operation_timeout_seconds);
        let adapter_key = transport.key().code().to_owned();
        let agent_code = context.agent_code.as_deref();
        let mut execution = super::super::external::ExternalExecution {
            transport,
            context: context.clone(),
            sink,
            result: std::sync::Mutex::new(None),
        };
        let mut binding = super::super::native_sessions::Binding::open(
            store.as_ref(),
            &session,
            &execution,
            resume,
            &self.0.native_bindings,
        )
        .await?;
        if !resume
            && adapter_key == "DSH_HEADLESS"
            && let Some(native) = binding.session.as_ref()
        {
            let probe_id = native.session_id.clone();
            let adoptable = tokio::task::spawn_blocking(move || {
                crate::application::session_import::providers::dsh::is_headless_adoptable_session(
                    &probe_id,
                )
            })
            .await
            .unwrap_or(true);
            if !adoptable {
                binding.session = None;
                execution.context.system_agent_session_id = None;
            }
        }
        let native_session_id = binding
            .session
            .as_ref()
            .map(|native| native.session_id.as_str());
        let cursor_revision = if let Some(agent_code) = agent_code {
            let (revision, preamble) = external_handoff::prepare_handoff_preamble(
                &framework,
                &session,
                &context.run_code,
                &adapter_key,
                agent_code,
                native_session_id,
            )
            .await?;
            if let Some(preamble) = preamble
                && let Some(message) = Arc::make_mut(&mut execution.context.messages)
                    .iter_mut()
                    .rfind(|message| message.role == "user")
            {
                message.parts.insert(
                    0,
                    crate::domain::agent::AgentMessagePart::Text { text: preamble },
                );
            }
            revision
        } else {
            None
        };
        request.extensions.insert(execution);
        tron_harness_capability::TronRunScope {
            platform_scope: context.is_platform_assistant(),
            user_code: context.user_code.clone().unwrap_or_else(|| "system".into()),
            workspace_code: context.workspace_code.clone(),
            session_code: session.clone(),
            run_code: context.run_code.clone(),
            task_code: context.execution_scope.task_code.clone(),
            agent_code: context
                .short_term_memory
                .as_ref()
                .and_then(|memory| memory.agent_code.clone()),
        }
        .attach(&mut request)
        .map_err(map)?;
        let execution = request
            .extensions
            .get::<super::super::external::ExternalExecution>()
            .expect("registered external execution");
        if let Some(native) = binding.session.clone() {
            request.extensions.insert(native);
        }
        self.ensure_open()
            .map_err(AgentInvocationError::RuntimeFailed)?;
        let trace_guard = self
            .telemetry()
            .await
            .map_err(|_| {
                crate::application::agent::AgentInvocationError::RuntimeFailed(
                    "telemetry unavailable".into(),
                )
            })?
            .begin(&context, &mut request)
            .map_err(|_| {
                crate::application::agent::AgentInvocationError::RuntimeFailed(
                    "trace registration failed".into(),
                )
            })?;
        let parent = eliteforge_agent_framework::current_continuation_parent();
        let result = if let Some(parent) = parent {
            let started = agent
                .start_continuation_with_output_owned::<eliteforge_agent_official_plugin_agui::AgUiStream>(
                    request, &parent,
                )
                .await;
            drop(admission);
            match started {
                Ok((handle, stream)) => {
                    self.wait_native_child(
                        agent.clone(),
                        handle,
                        stream,
                        &context,
                        registration.clone(),
                        trace_guard.trace_id(),
                    )
                    .await
                }
                Err(error) => Err(error),
            }
        } else {
            let started = agent
                .start_with_output::<eliteforge_agent_official_plugin_agui::AgUiStream>(request);
            drop(admission);
            match started {
                Ok((handle, stream)) => {
                    self.wait_native(
                        agent.clone(),
                        handle,
                        stream,
                        &context,
                        registration.clone(),
                        trace_guard.trace_id(),
                    )
                    .await
                }
                Err(error) => Err(error),
            }
        };
        trace_guard.finish(&result);
        drop(trace_guard);
        let native = execution
            .result
            .lock()
            .map_err(|_| {
                AgentInvocationError::RuntimeFailed("external result lock unavailable".into())
            })?
            .take();
        if let Some(Err(error)) = native {
            binding.failed().await?;
            return Err(error);
        }
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                binding.failed().await?;
                return Err(map(error));
            }
        };
        let mut native = native.ok_or_else(|| {
            AgentInvocationError::RuntimeFailed(
                "external runtime completed without a result".into(),
            )
        })??;
        native.native = Some(
            super::host_control::native_outcome(registration.run_id(), &result)
                .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?,
        );
        let mut snapshot = registration.snapshot(&result).map_err(map)?;
        snapshot.opaque = true;
        native.sdk_execution = Some(
            super::host_snapshot::product_snapshot(snapshot)
                .map_err(|error| AgentInvocationError::RuntimeFailed(error.to_string()))?,
        );
        binding.save(&native).await?;
        if result.status == fw::RunStatus::Completed {
            let db = self
                .shared_database()
                .await
                .map_err(|error| map(error.into()))?;
            let state_error =
                |error: AgentInvocationError| fw::StateError::Backend(error.message());
            db.transaction(async {
                let run_code = context.run_code.clone();
                let already_synced = db.call_read(move |connection| {
                    connection.query_row(
                        "SELECT EXISTS(SELECT 1 FROM ef_history_transcript_spans WHERE run_id=?1)",
                        [&run_code],
                        |row| row.get::<_, bool>(0),
                    )
                }).await.map_err(|error| fw::StateError::Backend(error.to_string()))?;
                if !already_synced
                    && let Some((generation, start, end)) = external_handoff::sync_main_conversation(
                        store.as_ref(), &session, &user_text, &native.final_output,
                    ).await.map_err(state_error)?
                {
                    let run_code = context.run_code.clone();
                    let session = session.clone();
                    db.call(move |connection| {
                        connection.execute(
                            "INSERT INTO ef_history_transcript_spans(run_id,session_id,branch,generation,start,end)
                             VALUES (?1,?2,'main',?3,?4,?5)",
                            rusqlite::params![run_code, session, generation, start, end],
                        )
                    }).await.map_err(|error| fw::StateError::Backend(error.to_string()))?;
                }
                if let (Some(agent_code), Some(native_session_id)) =
                    (agent_code, native.system_agent_session_id.as_deref().or(native_session_id))
                {
                    external_handoff::write_cursor(
                        &framework, &session, &adapter_key, agent_code, native_session_id,
                        cursor_revision, &context.run_code,
                    ).await.map_err(state_error)?;
                }
                Ok(())
            }).await.map_err(|error| map(error.into()))?;
        }
        Ok(native)
    }
}
