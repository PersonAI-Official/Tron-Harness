struct PreparedSendAdmission {
    session: ChatSession,
    agent: AgentInvocationService,
    active_run_reservation: crate::application::agent::ActiveRunGuard,
    _session_run_guard: SessionRunGuard,
    effective_agent_code: String,
    assistant_code: Option<String>,
    channel: ChatMessageChannel,
    artifact_actions: Vec<crate::domain::chat::ArtifactAction>,
    user_message: Option<ChatMessage>,
    invocation: AgentInvocationCommand,
    resumed_goal: Option<(String, u64)>,
    context_compaction: bool,
    supports_user_input_requests: bool,
    task_code_for_invocation: Option<String>,
    system_model_id_for_invocation: Option<String>,
    tools_for_invocation: Vec<crate::domain::agent::EffectiveTool>,
    resolved_model: AgentModelConfig,
}

struct PersistedSendOutcome {
    run: AgentInvocationResult,
    awaiting_user_input: bool,
    result_messages: Vec<ChatMessage>,
    user_input_request: Option<ChatUserInputRequest>,
}

/// Content and routing fields for a message persisted through `create_message*`.
pub(super) struct NewChatMessage<'a> {
    pub(super) session_code: &'a str,
    pub(super) run_code: Option<String>,
    pub(super) role: ChatMessageRole,
    pub(super) channel: ChatMessageChannel,
    pub(super) actor: &'a str,
    pub(super) content: &'a str,
    pub(super) attachments: Vec<ChatMessageAttachment>,
    pub(super) token_usage: Option<ModelTokenUsage>,
}

/// Model, caller identity and agent runtime shared by every chat send entry point.
pub struct SendMessageContext {
    pub resolved_model: AgentModelConfig,
    pub user_code: Option<String>,
    pub locale: Option<String>,
    pub llm_runtime: Option<LlmRuntimeService>,
    pub agent: AgentInvocationService,
}

/// Streaming and background options layered on top of [`SendMessageContext`].
pub(crate) struct SendStreamParams {
    pub(crate) sink: Option<ModelStreamSink>,
    pub(crate) admission_signal: Option<tokio::sync::oneshot::Sender<()>>,
    pub(crate) goal_resume: Option<(String, u64)>,
}

impl ChatService {
    pub fn send_message(
        &self,
        session_code: &str,
        command: SendChatMessageCommand,
        context: SendMessageContext,
    ) -> impl std::future::Future<Output = Result<ChatSendResult, ChatSendError>> {
        self.send_message_inner::<()>(
            session_code,
            command,
            context,
            SendStreamParams {
                sink: None,
                admission_signal: None,
                goal_resume: None,
            },
            None,
        )
    }

    pub fn send_message_stream(
        &self,
        session_code: &str,
        command: SendChatMessageCommand,
        context: SendMessageContext,
        sink: ModelStreamSink,
    ) -> impl std::future::Future<Output = Result<ChatSendResult, ChatSendError>> {
        self.send_message_inner::<()>(
            session_code,
            command,
            context,
            SendStreamParams {
                sink: Some(sink),
                admission_signal: None,
                goal_resume: None,
            },
            None,
        )
    }

    pub(crate) fn send_background_message(
        &self,
        session_code: &str,
        command: SendChatMessageCommand,
        context: SendMessageContext,
        presentation: &crate::application::agent::AgentAguiStreamService,
        admission_signal: Option<tokio::sync::oneshot::Sender<()>>,
    ) -> impl std::future::Future<Output = Result<ChatSendResult, ChatSendError>> {
        self.send_background_goal_message(
            session_code,
            command,
            context,
            presentation,
            admission_signal,
            None,
        )
    }

    pub(crate) fn send_background_goal_message(
        &self,
        session_code: &str,
        command: SendChatMessageCommand,
        context: SendMessageContext,
        presentation: &crate::application::agent::AgentAguiStreamService,
        admission_signal: Option<tokio::sync::oneshot::Sender<()>>,
        goal_resume: Option<(String, u64)>,
    ) -> impl std::future::Future<Output = Result<ChatSendResult, ChatSendError>> {
        self.send_streamed_message(
            session_code,
            command,
            context,
            Some(presentation),
            SendStreamParams {
                sink: Some(std::sync::Arc::new(|_| {})),
                admission_signal,
                goal_resume,
            },
        )
    }

    /// Unified streamed entry point for HTTP streaming, task execution and goal resume.
    /// The presentation watch guard stays alive for the whole send, including continuations.
    pub(crate) fn send_streamed_message(
        &self,
        session_code: &str,
        command: SendChatMessageCommand,
        context: SendMessageContext,
        presentation: Option<&crate::application::agent::AgentAguiStreamService>,
        stream: SendStreamParams,
    ) -> impl std::future::Future<Output = Result<ChatSendResult, ChatSendError>> {
        let watch = presentation.and_then(|service| service.watch(session_code));
        self.send_message_inner(session_code, command, context, stream, watch)
    }

    async fn send_message_inner<W>(
        &self,
        session_code: &str,
        command: SendChatMessageCommand,
        context: SendMessageContext,
        stream: SendStreamParams,
        _watch: Option<W>,
    ) -> Result<ChatSendResult, ChatSendError> {
        let SendMessageContext {
            resolved_model,
            user_code,
            locale,
            llm_runtime,
            agent,
        } = context;
        let SendStreamParams {
            sink,
            admission_signal,
            goal_resume,
        } = stream;
        // Declared before PreparedSendAdmission so Rust's reverse drop order
        // releases `_session_run_guard` before emitting `RunFinished`.
        let _run_notify_guard;
        let PreparedSendAdmission {
            session,
            agent,
            active_run_reservation,
            _session_run_guard,
            effective_agent_code,
            assistant_code,
            channel,
            artifact_actions,
            user_message,
            invocation,
            resumed_goal,
            context_compaction,
            supports_user_input_requests,
            task_code_for_invocation,
            system_model_id_for_invocation,
            tools_for_invocation,
            resolved_model,
        } = self.prepare_send_admission(
            session_code,
            command,
            SendMessageContext {
                resolved_model,
                user_code: user_code.clone(),
                locale: locale.clone(),
                llm_runtime,
                agent,
            },
            goal_resume,
        )?;
        let admitted_run_code = invocation.run_code.as_deref().unwrap_or_default();
        _run_notify_guard = self.start_session_run_notification(&session, admitted_run_code);
        if let Some(signal) = admission_signal {
            let _ = signal.send(());
        }
        let invocation_result = agent
            .invoke_reserved_with_stream(
                invocation,
                user_code.clone(),
                locale.clone(),
                sink,
                active_run_reservation,
            )
            .await;
        let run = match invocation_result {
            Ok(run) => run,
            Err(error) => {
                if let Some((goal_code, revision)) = resumed_goal
                    && let Some(memory) = &self.execution_memory {
                        // CAS prevents an old failure from undoing a later user decision.
                        if let Err(pause_error) =
                            memory.fail_goal_resume(session_code, &goal_code, revision)
                        {
                            tracing::warn!(
                                session_code,
                                ?pause_error,
                                "could not pause failed goal resume"
                            );
                        }
                    }
                return Err(ChatSendError::Agent(error));
            }
        };
        let PersistedSendOutcome {
            mut run,
            awaiting_user_input,
            mut result_messages,
            mut user_input_request,
        } = self.persist_invocation_outcome(
            session_code,
            channel,
            &artifact_actions,
            user_message,
            &effective_agent_code,
            run,
        )?;
        let locale_str =
            crate::shared::locale::SupportedLocale::from_request(locale.as_deref()).as_str();
        if !awaiting_user_input
            && !context_compaction
            && let Some(short_term_memory) = agent.short_term_memory()
        {
            // The goal driver is an independent Agent subsystem with its own
            // context preparation; keep its future behind a heap boundary so
            // the chat send state machine only carries the send itself.
            let goal_result = Box::pin(self.run_goal_continuations(
                session_code,
                &session,
                &effective_agent_code,
                task_code_for_invocation,
                system_model_id_for_invocation,
                resolved_model,
                tools_for_invocation,
                user_code,
                locale,
                agent,
                short_term_memory,
                run.clone(),
                run.system_agent_session_id.clone(),
                supports_user_input_requests,
            ))
            .await?;
            goal_result.merge_into(&mut run, &mut result_messages, &mut user_input_request);
        }
        self.finalize_send_result(
            session_code,
            assistant_code.as_deref(),
            run,
            result_messages,
            user_input_request,
            locale_str,
        )
    }

    /// Validate the request, admit the run and persist the user-side effects before invocation.
    /// Pure synchronous work so the async state machine only carries what it needs across awaits.
    fn prepare_send_admission(
        &self,
        session_code: &str,
        command: SendChatMessageCommand,
        context: SendMessageContext,
        goal_resume: Option<(String, u64)>,
    ) -> Result<PreparedSendAdmission, ChatSendError> {
        let SendMessageContext {
            resolved_model,
            user_code,
            locale,
            llm_runtime,
            agent,
        } = context;
        let artifact_actions = command
            .client_capabilities
            .as_ref()
            .and_then(|capabilities| capabilities.artifacts.as_ref())
            .map(|capabilities| capabilities.actions.clone())
            .unwrap_or_else(|| crate::domain::chat::ArtifactAction::PORTABLE.to_vec());
        eliteforge_agent_core::validate_annotations(&command.annotations)
            .map_err(|_| ChatSendError::Chat(ChatError::AnnotationsInvalid))?;
        let annotations = command.annotations;
        let content = normalized_optional(command.content).unwrap_or_default();
        let context_compaction = content.trim().eq_ignore_ascii_case("/compact");
        let attachments =
            normalize_chat_attachments(command.attachments).map_err(ChatSendError::Chat)?;
        if content.is_empty()
            && attachments.is_empty()
            && annotations.is_empty()
            && command.resume.is_empty()
        {
            return Err(ChatSendError::Chat(ChatError::MessageRequired));
        }
        let session = self
            .repository()
            .get_session(session_code)
            .map_err(ChatSendError::Chat)?;
        if session.status != crate::domain::chat::ChatSessionStatus::Active {
            return Err(ChatSendError::Chat(ChatError::SessionArchived));
        }
        self.repository()
            .validate_annotation_sources(session_code, &annotations)
            .map_err(ChatSendError::Chat)?;
        // Platform-special sessions (__assistant:*, __knowledge:*) stay bound to their persisted agent.
        let assistant_code = session
            .source_code
            .as_deref()
            .and_then(|source| source.strip_prefix("__assistant:"))
            .map(str::to_owned);
        let goal = super::composer_input::goal_objective(&content).map_err(ChatSendError::Chat)?;
        let autonomous_goal = goal.is_some()
            || goal_resume.is_some()
            || self
                .execution_memory
                .as_ref()
                .map(|memory| memory.get_active_goal(session_code))
                .transpose()
                .map_err(super::composer_input::goal_error)
                .map_err(ChatSendError::Chat)?
                .flatten()
                .is_some();
        let execution_mode = if session.plan_mode {
            crate::domain::agent::ToolExecutionMode::Plan
        } else if autonomous_goal || assistant_code.as_deref() == Some("memory-assistant") {
            // Memory maintenance runs unattended; auto-approve Ask tools while
            // the platform policy continues to deny tools configured as No.
            crate::domain::agent::ToolExecutionMode::AutoApprove
        } else {
            session.execution_mode
        };
        let agent = agent.with_tool_execution_mode(execution_mode);
        let agent = if let Some(assistant_code) = assistant_code.as_deref() {
            let service = agent.with_collaboration_owner(
                crate::domain::agent::AgentCollaborationOwner {
                    kind: "ASSISTANT".into(),
                    code: assistant_code.into(),
                    origin_session_code: Some(session.session_code.clone()),
                    task_code: session.task_code.clone(),
                },
            );
            service.with_platform_scope()
        } else {
            agent
        };
        let (attachments, invocation_attachments) = self
            .prepare_session_attachments(&session, attachments)
            .map_err(ChatSendError::Chat)?;
        let prompt = if command.resume.is_empty() {
            if !annotations.is_empty() {
                content.clone()
            } else {
                agent_prompt_for_content(&content)
            }
        } else {
            resume_prompt(&command.resume)
        };
        let transcript_user_content =
            resume_user_message(&command.resume).unwrap_or_else(|| content.clone());
        let should_generate_title = should_generate_manual_session_title(&session);
        let workspace_code = session.workspace_code.clone();
        let channel = if command
            .task_code
            .as_ref()
            .or(session.task_code.as_ref())
            .is_some()
        {
            ChatMessageChannel::TaskAgent
        } else {
            ChatMessageChannel::MainAgent
        };
        let effective_agent_code = if assistant_code.is_some() {
            session.agent_code.clone()
        } else {
            normalized_optional(command.agent_code.clone()).or(session.agent_code.clone())
        }
        .unwrap_or_else(|| MAIN_AGENT_CODE.to_string());
        let requested_skills = self
            .authorize_requested_skills(&effective_agent_code, &command.requested_skills)
            .map_err(ChatSendError::Chat)?;
        if goal.is_some() {
            self.ensure_goal_agent(&effective_agent_code)
                .map_err(ChatSendError::Chat)?;
        }
        let runtime_type = agent
            .runtime_type_for_admission(&workspace_code, &effective_agent_code)
            .map_err(ChatSendError::Agent)?;
        let reservation = self.reserve_run(
            session_code,
            command.run_code.clone(),
            runtime_type,
            context_compaction,
        )?;
        let run_code = reservation.run_code;
        let runtime_adapter_key = reservation.runtime_adapter_key;
        let active_run_reservation = reservation.guard;
        let _session_run_guard = acquire_session_run(self.coordinator_namespace, session_code)?;
        // The session was initially read before run admission. A location
        // change may have completed in that gap; never execute with that stale scope.
        let admitted = self
            .repository()
            .get_session(session_code)
            .map_err(ChatSendError::Chat)?;
        if admitted.status != session.status
            || admitted.project_code != session.project_code
            || admitted.directory_code != session.directory_code
            || admitted.working_directory_code != session.working_directory_code
        {
            return Err(ChatSendError::Chat(ChatError::SessionLocationChanged));
        }
        self.ensure_session_directory_available(session_code)
            .map_err(ChatSendError::Chat)?;
        let mapped_runtime_session_id = self
            .repository()
            .runtime_session_id(session_code, runtime_adapter_key, &effective_agent_code)
            .map_err(ChatSendError::Chat)?;
        if let Some(objective) = goal {
            self.apply_goal_command(session_code, objective, user_code.clone())
                .map_err(ChatSendError::Chat)?;
        }
        let user_message = if transcript_user_content.is_empty()
            && attachments.is_empty()
            && annotations.is_empty()
        {
            None
        } else {
            Some(self.create_message_with_skills(
                NewChatMessage {
                    session_code,
                    run_code: (!command.resume.is_empty()).then(|| run_code.clone()),
                    role: ChatMessageRole::User,
                    channel,
                    actor: agent.runtime_input_actor().unwrap_or("User"),
                    content: &transcript_user_content,
                    attachments: attachments.clone(),
                    token_usage: None,
                },
                requested_skills.clone(),
                annotations.clone(),
            )?)
        };
        if !transcript_user_content.is_empty() {
            let pending_provenance = command.message_sender_override.clone().map(|sender| {
                eliteforge_agent_core::MessageProvenance {
                    sender,
                    source: Some("AssistantAction".to_owned()),
                    correlation: None,
                }
            });
            self.active_runs.set_pending_user_message(
                session_code,
                &run_code,
                transcript_user_content.clone(),
                eliteforge_agent_core::unix_time_ms(),
                pending_provenance,
            );
        }
        if should_generate_title
            && !content.is_empty()
            && !context_compaction
            && let Some(llm_runtime) = llm_runtime
        {
            let chat_service = self.clone();
            let session_code = session_code.to_string();
            let workspace_code = workspace_code.clone();
            let user_message_content = content.clone();
            let title_run_code = run_code.clone();
            let title_locale = locale.clone();
            crate::app::telemetry::spawn_traced(async move {
                chat_service
                    .try_generate_manual_session_title(
                        &session_code,
                        &workspace_code,
                        &user_message_content,
                        &title_run_code,
                        title_locale,
                        llm_runtime,
                    )
                    .await;
            });
        }
        let project_scope = self
            .invocation_execution_scope(
                &session,
                command.workspace_code.as_deref(),
                !command.resume.is_empty(),
            )
            .map_err(ChatSendError::Chat)?;
        let task_code_for_invocation = command.task_code.or(session.task_code.clone());
        let supports_user_input_requests = command
            .client_capabilities
            .as_ref()
            .is_some_and(|capabilities| capabilities.user_input_requests);
        let system_model_id_for_invocation = command.system_model_id;
        let limits_for_invocation = command.limits;
        let tools_for_invocation = command.tools;
        let invocation = AgentInvocationCommand {
            run_code: Some(run_code),
            prompt: Some(prompt),
            workspace_code: Some(workspace_code.clone()),
            conversation_code: Some(session.session_code.clone()),
            agent_code: Some(effective_agent_code.clone()),
            system_agent_session_id: resolve_system_agent_session_id(
                runtime_type != crate::domain::agent::AgentRuntimeType::React,
                session.agent_code.as_deref(),
                &effective_agent_code,
                mapped_runtime_session_id,
                session.system_agent_session_id.as_deref(),
            ),
            execution_scope_override: project_scope,
            task_code: task_code_for_invocation.clone(),
            model: Some(resolved_model.clone()),
            system_model_id: system_model_id_for_invocation.clone(),
            limits: limits_for_invocation,
            tools: tools_for_invocation.clone(),
            attachments: invocation_attachments,
            page_context: command.page_context,
            navigation_domain_code: command.navigation_domain_code,
            supports_user_input_requests,
            transcript_input_kind: None,
            transcript_input_metadata: Some(json!({"annotations": annotations, "requestedSkills": requested_skills, "resume": command.resume, "a2uiClientCapabilities":command.client_capabilities.and_then(|c|c.a2ui),"a2uiMetadata":command.a2ui_metadata,"contextCompaction": context_compaction})),
            message_sender_override: command.message_sender_override,
        };
        let resumed_goal = if let Some((goal_code, revision)) = goal_resume {
            self.ensure_goal_agent(&effective_agent_code)
                .map_err(ChatSendError::Chat)?;
            let memory = self
                .execution_memory
                .as_ref()
                .ok_or(ChatSendError::Chat(ChatError::GoalCommandUnavailable))?;
            let view = memory
                .resume_goal_at_revision(
                    crate::application::short_term_memory::GoalSessionCommand {
                        session_code: session_code.into(),
                        goal_code: Some(goal_code.clone()),
                    },
                    revision,
                )
                .map_err(super::composer_input::goal_error)
                .map_err(ChatSendError::Chat)?;
            Some((goal_code, view.goal.revision as u64))
        } else {
            None
        };
        Ok(PreparedSendAdmission {
            session,
            agent,
            active_run_reservation,
            _session_run_guard,
            effective_agent_code,
            assistant_code,
            channel,
            artifact_actions,
            user_message,
            invocation,
            resumed_goal,
            context_compaction,
            supports_user_input_requests,
            task_code_for_invocation,
            system_model_id_for_invocation,
            tools_for_invocation,
            resolved_model,
        })
    }

    /// Persist the assistant outcome and session run state after a successful invocation.
    fn persist_invocation_outcome(
        &self,
        session_code: &str,
        channel: ChatMessageChannel,
        artifact_actions: &[crate::domain::chat::ArtifactAction],
        user_message: Option<ChatMessage>,
        effective_agent_code: &str,
        run: AgentInvocationResult,
    ) -> Result<PersistedSendOutcome, ChatSendError> {
        let awaiting_user_input = run.status == "AWAITING_USER_INPUT";
        let (assistant_content, user_input_request) = if awaiting_user_input {
            paused_run_presentation(&run)?
        } else {
            (run.final_output.clone(), None)
        };
        let mut assistant_message = self.create_message(NewChatMessage {
            session_code,
            run_code: Some(run.run_code.clone()),
            role: ChatMessageRole::Assistant,
            channel,
            actor: "Assistant",
            content: &assistant_content,
            attachments: Vec::new(),
            token_usage: run.token_usage,
        })?;
        if !run.artifact_records.is_empty() {
            self.repository()
                .append_artifacts(
                    session_code,
                    &run.run_code,
                    &assistant_message.message_code,
                    &run.artifact_records,
                )
                .map_err(ChatSendError::Chat)?;
            assistant_message.artifacts =
                crate::domain::chat::ChatArtifacts::from_records_with_actions(
                    &run.artifact_records,
                    artifact_actions,
                );
        }
        let mut result_messages = user_message.into_iter().collect::<Vec<_>>();
        result_messages.push(assistant_message.clone());
        let user_input_request = if let Some(raw) = user_input_request {
            Some(self.persist_user_input_request(
                session_code,
                &run,
                &assistant_message,
                raw,
            )?)
        } else {
            None
        };
        let updated_at = current_timestamp();
        if let Some(runtime_session_id) = run.system_agent_session_id.as_deref() {
            self.repository()
                .upsert_runtime_session(
                    session_code,
                    run.runtime_adapter_key.as_str(),
                    effective_agent_code,
                    runtime_session_id,
                    Some(run.run_code.as_str()),
                    &updated_at,
                )
                .map_err(ChatSendError::Chat)?;
        }
        self.repository()
            .update_session_run(
                session_code,
                &run.run_code,
                run.status,
                Some(effective_agent_code),
                run.system_agent_session_id.as_deref(),
                &updated_at,
            )
            .map_err(ChatSendError::Chat)?;
        Ok(PersistedSendOutcome {
            run,
            awaiting_user_input,
            result_messages,
            user_input_request,
        })
    }

    /// Reload the session and emit awaiting-input notifications before building the send result.
    fn finalize_send_result(
        &self,
        session_code: &str,
        assistant_code: Option<&str>,
        run: AgentInvocationResult,
        result_messages: Vec<ChatMessage>,
        user_input_request: Option<ChatUserInputRequest>,
        locale: &str,
    ) -> Result<ChatSendResult, ChatSendError> {
        let updated_session = self
            .repository()
            .get_session(session_code)
            .map_err(ChatSendError::Chat)?;
        if let Some(assistants) = self.assistants.get() {
            if let Err(error) = assistants.resolve_notifications_by_dedup_prefix(&format!(
                "chat-awaiting-input:{session_code}:"
            )) {
                tracing::warn!(%error, session_code, "failed to resolve prior interaction notifications");
            }
            if run.status == "AWAITING_USER_INPUT" {
                self.notify_awaiting_user_input(
                    assistants,
                    &updated_session,
                    assistant_code,
                    &run,
                    user_input_request.as_ref(),
                    locale,
                );
            }
        }
        Ok(ChatSendResult {
            session: updated_session,
            run,
            messages: result_messages,
            user_input_request,
        })
    }

    pub(super) fn persist_user_input_request(
        &self,
        session_code: &str,
        run: &AgentInvocationResult,
        assistant_message: &ChatMessage,
        raw: RawUserInputRequest,
    ) -> Result<ChatUserInputRequest, ChatSendError> {
        let questions = raw
            .questions
            .into_iter()
            .map(|question| ChatUserInputQuestion {
                question_code: question.id,
                question: question.question,
                options: question
                    .options
                    .into_iter()
                    .map(|option| ChatUserInputOption {
                        option_code: option.id,
                        label: option.label,
                        description: option.description,
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        if questions.is_empty() {
            return Err(ChatSendError::Agent(AgentInvocationError::RuntimeFailed(
                "chat_ask_user returned no questions".into(),
            )));
        }
        let request = ChatUserInputRequest {
            request_code: raw
                .framework_interaction_id
                .ok_or_else(|| {
                    ChatSendError::Agent(AgentInvocationError::RuntimeFailed(
                        "user question is missing its Framework interaction identity".into(),
                    ))
                })?
                .to_string(),
            session_code: session_code.to_string(),
            run_code: run.run_code.clone(),
            assistant_message_code: Some(assistant_message.message_code.clone()),
            intro: raw.intro,
            questions,
            answers: None,
            model_code: Some(run.model_code.clone()),
            reasoning_effort: run.reasoning_effort,
            status: ChatUserInputRequestStatus::Pending,
            requested_at: current_timestamp(),
            answered_at: None,
        };
        self.repository()
            .create_user_input_request(&request)
            .map_err(ChatSendError::Chat)?;
        if let Some(assistants)=self.assistants.get() {
            assistants.record_soul_question(session_code,&request.request_code).map_err(|_|ChatSendError::Chat(ChatError::StorageFailure))?;
        }
        Ok(request)
    }

    fn prepare_session_attachments(
        &self,
        session: &ChatSession,
        attachments: Vec<ChatMessageAttachment>,
    ) -> Result<(Vec<ChatMessageAttachment>, Vec<ChatMessageAttachment>), ChatError> {
        if attachments
            .iter()
            .all(|attachment| attachment.resource_code.is_none())
        {
            return Ok((attachments.clone(), attachments));
        }
        let resources = self.resources.as_ref().ok_or(ChatError::StorageFailure)?;
        let mut persisted = Vec::with_capacity(attachments.len());
        let mut invocation = Vec::with_capacity(attachments.len());
        for mut attachment in attachments {
            let Some(attachment_code) = attachment.resource_code.clone() else {
                invocation.push(attachment.clone());
                persisted.push(attachment);
                continue;
            };
            let (record, bytes) = resources
                .read_chat_session_attachment(
                    &session.workspace_code,
                    &session.session_code,
                    &attachment_code,
                )
                .map_err(chat_error_from_resource)?;
            apply_attachment_record(&mut attachment, &record);
            let mut agent_attachment = attachment.clone();
            hydrate_attachment_for_agent(&mut agent_attachment, &record, &bytes);
            persisted.push(attachment);
            invocation.push(agent_attachment);
        }
        Ok((persisted, invocation))
    }

    pub(super) fn create_message(
        &self,
        message: NewChatMessage<'_>,
    ) -> Result<ChatMessage, ChatSendError> {
        self.create_message_with_skills(message, Vec::new(), Vec::new())
    }

    pub(super) fn create_message_with_skills(
        &self,
        message: NewChatMessage<'_>,
        requested_skills: Vec<String>,
        annotations: Vec<eliteforge_agent_core::MessageAnnotation>,
    ) -> Result<ChatMessage, ChatSendError> {
        let NewChatMessage {
            session_code,
            run_code,
            role,
            channel,
            actor,
            content,
            attachments,
            token_usage,
        } = message;
        let id = self
            .id_provider
            .next_id()
            .map_err(|_| ChatSendError::Chat(ChatError::StorageFailure))?
            .value();
        let message = ChatMessage {
            annotations,
            id,
            message_code: format!("MSG-{id}"),
            session_code: session_code.to_string(),
            run_code,
            role,
            channel,
            actor: actor.into(),
            content: content.into(),
            requested_skills,
            attachments,
            input_tokens: token_usage.map(|usage| usage.input_tokens),
            output_tokens: token_usage.map(|usage| usage.output_tokens),
            total_tokens: token_usage.map(|usage| usage.total_tokens),
            created_at: current_timestamp(),
            artifacts: None,
        };
        let mut repository = self.repository();
        repository
            .create_message(&message)
            .map_err(ChatSendError::Chat)?;
        Ok(message)
    }

    fn notify_awaiting_user_input(
        &self,
        assistants: &crate::application::assistant::AssistantService,
        session: &ChatSession,
        assistant_code: Option<&str>,
        run: &AgentInvocationResult,
        user_input_request: Option<&ChatUserInputRequest>,
        locale: &str,
    ) {
        use crate::domain::agent::AgentNativeInteractionKind;
        use crate::domain::assistant::AssistantSessionPurpose;

        let interactions = run
            .native
            .as_ref()
            .map(|native| native.interactions.as_slice())
            .unwrap_or(&[]);
        let is_approval = interactions
            .iter()
            .any(|item| matches!(item.kind, AgentNativeInteractionKind::Approval { .. }));
        let session_name = {
            let trimmed = session.title.trim();
            if trimmed.is_empty() {
                assistant_code.unwrap_or(session.session_code.as_str())
            } else {
                trimmed
            }
        };
        let title = if is_approval {
            tron_i18n::t!(
                "tron.chat.notification.approval_required_title",
                locale = locale,
                session = session_name
            )
        } else {
            tron_i18n::t!(
                "tron.chat.notification.input_required_title",
                locale = locale,
                session = session_name
            )
        };
        let detail = user_input_request
            .and_then(|req| {
                let intro = req.intro.trim();
                if !intro.is_empty() {
                    Some(intro.to_owned())
                } else {
                    req.questions
                        .first()
                        .map(|q| q.question.trim().to_owned())
                        .filter(|q| !q.is_empty())
                }
            })
            .or_else(|| {
                interactions.iter().find_map(|item| {
                    serde_json::from_value::<eliteforge_agent_core::Content>(item.prompt.clone())
                        .ok()
                        .map(|content| content.text().trim().to_owned())
                        .filter(|text| !text.is_empty())
                        .or_else(|| {
                            item.prompt
                                .as_str()
                                .map(str::trim)
                                .filter(|text| !text.is_empty())
                                .map(str::to_owned)
                        })
                })
            })
            .unwrap_or_else(|| {
                tron_i18n::t!(
                    "tron.chat.notification.awaiting_input_default_body",
                    locale = locale
                )
                .into_owned()
            });
        let body = if detail.chars().count() > 500 {
            format!("{}…", detail.chars().take(500).collect::<String>())
        } else {
            detail
        };
        let href = match assistant_code {
            Some(assistant) => {
                let is_interactive = assistants
                    .session(&session.session_code)
                    .ok()
                    .flatten()
                    .is_some_and(|record| record.purpose == AssistantSessionPurpose::Interactive);
                if is_interactive {
                    format!(
                        "/assistants?assistant={}&tab=conversation",
                        percent_encode_component(assistant)
                    )
                } else {
                    format!(
                        "/assistants?assistant={}&session={}&tab=history",
                        percent_encode_component(assistant),
                        percent_encode_component(&session.session_code)
                    )
                }
            }
            None => format!(
                "/chats?sessionCode={}",
                percent_encode_component(&session.session_code)
            ),
        };
        let input = crate::application::assistant::NotificationInput {
            dedup_key: format!("chat-awaiting-input:{}:{}", session.session_code, run.run_code),
            assistant_code: assistant_code.map(str::to_owned),
            title,
            body,
            category: "Interaction".into(),
            target: json!({
                "href": href,
                "assistantCode": assistant_code,
                "sessionCode": session.session_code,
                "workspaceCode": session.workspace_code,
                "runCode": run.run_code,
                "changeKind": "NeedsDecision",
            }),
        };
        if let Err(error) = assistants.notify(input) {
            tracing::warn!(%error, session_code = %session.session_code, "failed to create awaiting-input notification");
        }
    }

    pub(super) fn repository(&self) -> std::sync::MutexGuard<'_, Box<dyn ChatRepository>> {
        self.repository
            .lock()
            .expect("chat repository mutex poisoned")
    }
}

fn resolve_system_agent_session_id(
    is_external_runtime: bool,
    session_agent_code: Option<&str>,
    effective_agent_code: &str,
    mapped_runtime_session_id: Option<String>,
    legacy_session_runtime_id: Option<&str>,
) -> Option<String> {
    if !is_external_runtime {
        return None;
    }
    mapped_runtime_session_id.or_else(|| {
        (session_agent_code == Some(effective_agent_code))
            .then(|| legacy_session_runtime_id.map(str::to_owned))
            .flatten()
    })
}

fn percent_encode_component(input: &str) -> String {
    let mut encoded = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push('%');
            encoded.push_str(&format!("{byte:02X}"));
        }
    }
    encoded
}
