//! Human interventions reuse native Thread history and interaction continuations.
use super::*;
use crate::application::agent::AgentInvocationService;

impl FrameworkHost {
    async fn intervention_runtime(
        &self,
        assistant: &str,
        id: &str,
        user: &str,
        locale: &str,
        service: &AgentInvocationService,
    ) -> Result<(Runtime, Arc<Thread>), fw::AgentError> {
        let record = self
            .thread_record(id)
            .await?
            .filter(|record| {
                !record.closed
                    && record.owner.kind == "ASSISTANT"
                    && record.owner.code == assistant
                    && record.user_code.as_deref() == Some(user)
            })
            .ok_or_else(|| failure("thread not found"))?;
        // Platform route authenticates the human. Keep the original owner and authorization scope.
        let builder = service
            .run_context_builder()
            .with_execution_identity(record.workspace_code.is_empty(), Some(record.owner.clone()));
        let resolved = if record.workspace_code.is_empty() {
            builder
                .agent_management()
                .resolve_platform_agent_runtime(Some(&record.agent_code))
        } else {
            builder
                .agent_management()
                .resolve_workspace_agent_runtime(&record.workspace_code, Some(&record.agent_code))
        }
        .map_err(|error| failure(format!("Agent unavailable: {error:?}")))?;
        let model = if let Some(model) = &resolved.system_model_id {
            crate::application::agent::build_system_runtime_model_config(model, None)
        } else {
            let router = builder
                .model_router()
                .ok_or_else(|| failure("Agent Auto model router is unavailable"))?;
            let (model, _) = router
                .resolve_initial(&record.workspace_code, id, &record.agent_code, None)
                .map_err(|error| failure(error.to_string()))?;
            model
        };
        let mut command: AgentInvocationCommand = serde_json::from_value(serde_json::json!({"prompt":"Prepare human Thread intervention","workspaceCode":record.workspace_code,"agentCode":record.agent_code,"model":model})).map_err(failure)?;
        command.execution_scope_override = Some(record.execution_scope.clone());
        let prepared = builder
            .prepare(command, record.user_code.clone(), Some(locale.into()))
            .await
            .map_err(|error| failure(error.message()))?;
        let runtime = Runtime {
            host: Arc::downgrade(&self.0),
            builder,
            context: prepared.context,
        };
        let thread = runtime.thread(id).await?;
        Ok((runtime, thread))
    }
    pub async fn assistant_thread_send(
        &self,
        assistant: &str,
        id: &str,
        message: &str,
        user: &str,
        locale: &str,
        service: &AgentInvocationService,
    ) -> Result<fw::ThreadSummary, fw::AgentError> {
        if message.trim().is_empty() {
            return Err(failure("Thread message cannot be empty"));
        }
        let (runtime, thread) =
            Box::pin(self.intervention_runtime(assistant, id, user, locale, service)).await?;
        let _transition = thread.transition.lock().await;
        runtime.ensure_registered(id, &thread).await?;
        match &thread.state.lock().unwrap().summary.status {
            fw::ThreadStatus::Running => return Err(fw::AgentError::SessionBusy(id.into())),
            fw::ThreadStatus::AwaitingInput => {
                return Err(failure("thread is awaiting input; answer the interaction"));
            }
            _ => {}
        }
        let request = fw::RunRequest::new(id, message).with_locale(locale);
        let (_, request, _) = Box::pin(runtime.prepare_owned(PrepareOwnedRequest {
            request,
            session: id.into(),
            base: &thread.context,
            caller_context: &runtime.context,
            harness: service.collaboration_harness().map_err(failure)?,
            parent: None,
            limits: ExecutionLimits::AgentDefinition,
            sender: Some(human(user)),
            session_preparation: SessionPreparation::Existing,
        }))
        .await?;
        runtime
            .launch(
                thread.clone(),
                request,
                None,
                fw::ThreadRunCause::Message,
                None,
            )
            .await
    }
    /// Recover a failed collaboration thread on behalf of its owning PersonAI.
    /// Rejects threads that are not in the `Failed` state and tags the message with
    /// the supplied ASSISTANT sender instead of impersonating a human user.
    pub async fn assistant_thread_recover(
        &self,
        request: AssistantThreadRecoveryRequest<'_>,
        service: &AgentInvocationService,
    ) -> Result<fw::ThreadSummary, fw::AgentError> {
        if request.message.trim().is_empty() {
            return Err(failure("Thread recovery message cannot be empty"));
        }
        let (runtime, thread) = Box::pin(self.intervention_runtime(
            request.assistant,
            request.thread_id,
            request.user,
            request.locale,
            service,
        ))
        .await?;
        let _transition = thread.transition.lock().await;
        runtime.ensure_registered(request.thread_id, &thread).await?;
        match &thread.state.lock().unwrap().summary.status {
            fw::ThreadStatus::Failed => {}
            fw::ThreadStatus::Running => {
                return Err(fw::AgentError::SessionBusy(request.thread_id.into()));
            }
            other => {
                return Err(failure(format!(
                    "thread is not failed (current status: {other:?})"
                )));
            }
        }
        let run_request =
            fw::RunRequest::new(request.thread_id, request.message).with_locale(request.locale);
        let (_, run_request, _) = Box::pin(runtime.prepare_owned(PrepareOwnedRequest {
            request: run_request,
            session: request.thread_id.into(),
            base: &thread.context,
            caller_context: &runtime.context,
            harness: service.collaboration_harness().map_err(failure)?,
            parent: None,
            limits: ExecutionLimits::AgentDefinition,
            sender: Some(request.sender),
            session_preparation: SessionPreparation::Existing,
        }))
        .await?;
        runtime
            .launch(
                thread.clone(),
                run_request,
                None,
                fw::ThreadRunCause::Message,
                None,
            )
            .await
    }
}

pub struct AssistantThreadRecoveryRequest<'a> {
    pub assistant: &'a str,
    pub thread_id: &'a str,
    pub message: &'a str,
    pub user: &'a str,
    pub locale: &'a str,
    pub sender: fw::MessageSender,
}

impl FrameworkHost {
    pub async fn assistant_thread_answer(
        &self,
        assistant: &str,
        id: &str,
        answers: Vec<(fw::RunId, serde_json::Value)>,
        user: &str,
        locale: &str,
        service: &AgentInvocationService,
    ) -> Result<fw::ThreadSummary, fw::AgentError> {
        let (runtime, thread) =
            Box::pin(self.intervention_runtime(assistant, id, user, locale, service)).await?;
        let _transition = thread.transition.lock().await;
        runtime.ensure_registered(id, &thread).await?;
        if thread.state.lock().unwrap().summary.status != fw::ThreadStatus::AwaitingInput {
            return Err(failure("thread is not awaiting input"));
        }
        let interaction = answers
            .first()
            .ok_or_else(|| failure("interaction answers are required"))?
            .0;
        let ids: Vec<_> = answers.iter().map(|(id, _)| *id).collect();
        if ids.iter().collect::<std::collections::BTreeSet<_>>().len() != ids.len() {
            return Err(failure("duplicate interaction response"));
        }
        let records = thread.agent.interactions(id, &ids).await?;
        let run = records
            .first()
            .ok_or_else(|| failure("interaction not found"))?
            .run_id;
        for (record, (_, value)) in records.iter().zip(&answers) {
            if record.run_id != run {
                return Err(failure("responses belong to different logical runs"));
            }
            super::host_interactions::validate_record_response(record, value.clone())
                .map_err(|error| failure(error.to_string()))?;
        }
        let mut request = None;
        for (interaction, value) in answers {
            request = Some(thread.agent.answer(id, interaction, value).await?);
        }
        let request = request.ok_or_else(|| failure("interaction answers are required"))?;
        let (_, request, _) = Box::pin(runtime.prepare_owned(PrepareOwnedRequest {
            request,
            session: id.into(),
            base: &thread.context,
            caller_context: &runtime.context,
            harness: service.collaboration_harness().map_err(failure)?,
            parent: None,
            limits: ExecutionLimits::AgentDefinition,
            sender: Some(human(user)),
            session_preparation: SessionPreparation::Existing,
        }))
        .await?;
        runtime
            .launch(
                thread.clone(),
                request,
                None,
                fw::ThreadRunCause::InteractionResponse,
                Some(interaction),
            )
            .await
    }
}
fn human(user: &str) -> fw::MessageSender {
    fw::MessageSender {
        kind: "HUMAN".into(),
        id: Some(user.into()),
        display_name: Some(user.into()),
        avatar_url: None,
    }
}
