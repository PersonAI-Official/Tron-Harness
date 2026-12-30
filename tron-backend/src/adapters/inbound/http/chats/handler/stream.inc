pub async fn send_message(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(session_code): Path<String>,
    Json(request): Json<SendChatMessageRequest>,
) -> Response {
    let mut request = SendChatMessageCommand::from(request);
    let Ok(session) = state.chats.get_session(&session_code) else {
        return chat_error_response(ChatError::SessionNotFound);
    };
    if let Err(error) = state.chats.ensure_session_writable(&session_code) {
        return chat_error_response(error);
    }
    if let Err(error) = state.chats.ensure_session_directory_available(&session_code) {
        return chat_error_response(error);
    }
    if let Err(response) = ensure_no_active_run(&state, &session_code) {
        return *response;
    }
    if let Err(response) = ensure_native_resume(&state, &session_code, &request.resume).await {
        return response;
    }
    let resolved_runtime = match resolve_chat_agent_runtime(&state, &session, &request) {
        Ok(runtime) => runtime,
        Err(error) => return chat_send_error_response(error),
    };
    if let Err(error) = state.chats.validate_composer_input(&shared::effective_agent_code(&session, &request), request.content.as_deref().unwrap_or_default(), &request.requested_skills) {
        return chat_error_response(error);
    }
    let run_code = request.run_code.clone().unwrap_or_else(generate_agent_run_code);
    request.run_code = Some(run_code.clone());
    let prepared_model = match prepare_send_model(&state, &session, &request, &resolved_runtime) {
        Ok(model) => model,
        Err(error) => return chat_send_error_response(error),
    };
    let auto_model_route = prepared_model.auto_route.clone();
    let auto_model_router = prepared_model.auto_router.clone();
    let resolved_model = prepared_model.config;
    if let Err(error) = state.model_providers.record_requested_runtime_snapshot(
        Some(&run_code),
        &session.session_code,
        &session.workspace_code,
        &resolved_model,
    ) {
        return chat_send_error_response(ChatSendError::Agent(
            crate::application::agent::AgentInvocationError::RuntimeFailed(error.to_string()),
        ));
    }
    let resolved_model = crate::adapters::outbound::model::with_person_ai_conversation(
        resolved_model,
        &session.session_code,
        Some(&run_code),
    );

    let agent_service = AgentInvocationService::new(
        state.workspaces.clone(),
        state.variables.clone(),
        state.skills.clone(),
        state.agent_management.clone(),
        state.agent_runs.clone(),
        state.mcp.clone(),
        state.event_bus.clone(),
        state.agent_model_client.clone(),
        state.agent_tool_registry.clone(),
        state.runtime_http_client.clone(),
    )
    .with_framework_host(state.agent_framework.clone())
    .with_assistant_work_context(state.assistants.clone())
    .with_directory_inspector(Some(std::sync::Arc::new(
        crate::adapters::outbound::application_directory::GitApplicationDirectoryInspector,
    )))
    .with_short_term_memory(state.short_term_memory.clone())
    .with_active_runs(state.active_runs.clone())
    .with_prompt_service(state.prompts.clone())
    .with_profiles(state.profiles.clone())
    .with_navigation(state.navigation.clone())
    .with_auto_model_route(auto_model_route, auto_model_router);
    let agent_service = match state.session_time_zone(&session) {
        Some(time_zone) => agent_service.with_time_zone(time_zone),
        None => agent_service,
    };
    match state
        .chats
        .send_message(
            &session_code,
            request,
            SendMessageContext {
                resolved_model,
                user_code: Some(auth.user().user_code.clone()),
                locale: Some(auth.locale.clone()),
                llm_runtime: Some(state.llm_runtime.clone()),
                agent: agent_service,
            },
        )
        .await
    {
        Ok(result) => {
            if result.session.source_code.as_deref().is_some_and(|source| source.starts_with("__assistant:"))
                && result.run.status == "COMPLETED"
                && let Err(error) = state.assistants.resolve_awaiting_input(&session_code, &result.run.final_output) {
                    tracing::error!("PersonAI human response resolution: {error}");
                    return chat_send_error_response(ChatSendError::Agent(crate::application::agent::AgentInvocationError::RuntimeFailed(error.to_string())));
                }
            Json(ApiResponse::success(result)).into_response()
        },
        Err(error) => chat_send_error_response(error),
    }
}

pub(crate) fn ensure_no_active_run(
    state: &AppState,
    session_code: &str,
) -> Result<(), Box<Response>> {
    match state.active_runs.snapshot(session_code) {
        Ok(None) => Ok(()),
        Ok(Some(active_run)) => Err(Box::new(chat_send_error_response(
            ChatSendError::RunAlreadyActive {
            active_run_code: Some(active_run.run_code),
            },
        ))),
        Err(error) => Err(Box::new(chat_send_error_response(ChatSendError::Agent(
            crate::application::agent::AgentInvocationError::RuntimeFailed(error.to_string()),
        )))),
    }
}

pub async fn steer_message(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    request: Result<Json<SteerChatMessageRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match request {
        Ok(request) => request,
        Err(error) => return steer_chat_message_request_rejection_response(error),
    };
    match state.chats.steer_message(SteerChatMessageCommand {
        page_context: request.page_context,
        annotations: request.annotations,
        session_code: request.session_code,
        expected_run_code: request.expected_run_code,
        content: request.content,
        attachments: request.attachments,
        requested_skills: request.requested_skills,
    }) {
        Ok(result) => {
            Json(ApiResponse::success(ChatSteerResultResponse::from(result))).into_response()
        }
        Err(error) => chat_steer_error_response(error),
    }
}

pub async fn stream_message(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(session_code): Path<String>,
    Json(request): Json<StreamChatMessageRequest>,
) -> Response {
    if request.task_execution {
        return crate::adapters::inbound::http::tasks::task_error_response(
            crate::domain::task::TaskError::InvalidRequest,
        );
    }
    stream_message_command(state, auth, session_code, request.into()).await
}

struct StartedChatRun {
    run_code: String,
    supports_steer: bool,
    initial_cursor: Option<u64>,
    run_task: tokio::task::JoinHandle<()>,
    completion_receiver: tokio::sync::mpsc::Receiver<ChatSsePayload>,
    stream_locale: SupportedLocale,
}

pub(crate) async fn start_goal_chat_run(
    state: &AppState, auth: RequestAuthContext, session_code: String,
    request: SendChatMessageCommand, goal_resume: (String, u64),
) -> Result<String, Response> {
    let started = start_chat_run(state, auth, session_code, request, false, Some(goal_resume)).await?;
    // The background send owns presentation recording; dropping its handle detaches.
    Ok(started.run_code)
}

pub(crate) async fn start_task_chat_run(
    state: &AppState,
    auth: RequestAuthContext,
    session_code: String,
    request: SendChatMessageCommand,
) -> Result<(), Response> {
    start_chat_run(state, auth, session_code, request, true, None).await?;
    Ok(())
}

async fn start_chat_run(
    state: &AppState,
    auth: RequestAuthContext,
    session_code: String,
    mut request: SendChatMessageCommand,
    task_execution: bool,
    goal_resume: Option<(String, u64)>,
) -> Result<StartedChatRun, Response> {
    let is_goal_resume = goal_resume.is_some();
    let background = task_execution || is_goal_resume;
    let stream_locale = SupportedLocale::from_raw(&auth.locale);
    let Ok(session) = state.chats.get_session(&session_code) else {
        return Err(chat_error_response(ChatError::SessionNotFound));
    };
    if let Err(error) = state.chats.ensure_session_writable(&session_code) {
        return Err(chat_error_response(error));
    }
    if let Err(error) = state.chats.ensure_session_directory_available(&session_code) {
        return Err(chat_error_response(error));
    }
    ensure_no_active_run(state, &session_code).map_err(|response| *response)?;
    ensure_native_resume(state, &session_code, &request.resume).await?;
    let resolved_runtime = match resolve_chat_agent_runtime(state, &session, &request) {
        Ok(runtime) => runtime,
        Err(error) => return Err(chat_send_error_response(error)),
    };
    let supports_steer = matches!(resolved_runtime.runtime_type, AgentRuntimeType::React);
    if let Err(error) = state.chats.validate_composer_input(&shared::effective_agent_code(&session, &request), request.content.as_deref().unwrap_or_default(), &request.requested_skills) {
        return Err(chat_error_response(error));
    }
    let run_code = request.run_code.clone().unwrap_or_else(generate_agent_run_code);
    request.run_code = Some(run_code.clone());
    let prepared_model = match prepare_send_model(state, &session, &request, &resolved_runtime) {
        Ok(model) => model,
        Err(error) => return Err(chat_send_error_response(error)),
    };
    let auto_model_route = prepared_model.auto_route.clone();
    let auto_model_router = prepared_model.auto_router.clone();
    let resolved_model = prepared_model.config;
    if let Err(error) = state.model_providers.record_requested_runtime_snapshot(
        Some(&run_code),
        &session.session_code,
        &session.workspace_code,
        &resolved_model,
    ) {
        return Err(chat_send_error_response(ChatSendError::Agent(
            crate::application::agent::AgentInvocationError::RuntimeFailed(error.to_string()),
        )));
    }
    let resolved_model = crate::adapters::outbound::model::with_person_ai_conversation(
        resolved_model,
        &session.session_code,
        Some(&run_code),
    );

    if task_execution {
        let Some(task_code) = session.task_code.as_deref() else {
            return Err(crate::adapters::inbound::http::tasks::task_error_response(
                crate::domain::task::TaskError::InvalidRequest,
            ));
        };
        if session.source_type != crate::domain::chat::ChatSessionSourceType::Task
            || session.last_run_code.is_some()
            || request.task_code.as_deref() != Some(task_code)
        {
            return Err(crate::adapters::inbound::http::tasks::task_error_response(
                crate::domain::task::TaskError::InvalidRequest,
            ));
        }
        if let Err(error) = state
            .tasks
            .begin_task_execution(task_code, &session_code, &run_code)
        {
            return Err(crate::adapters::inbound::http::tasks::task_error_response(error));
        }
    }

    let agui_stream = state.agent_presentation.clone();
    let initial_cursor = if !task_execution {
        let _ = agui_stream.activate(&session_code);
        agui_stream.latest_protocol_cursor(&session_code)
    } else {
        None
    };

    let (completion_sender, mut completion_receiver) =
        tokio::sync::mpsc::channel::<ChatSsePayload>(1);
    let chats = state.chats.clone();
    let session_code_for_task = session_code.clone();
    let run_code_for_task = run_code.clone();
    let task_execution_record = task_execution
        .then(|| session.task_code.clone().map(|task_code| (task_code, run_code.clone())))
        .flatten();
    let tasks = state.tasks.clone();
    let user_code = Some(auth.user().user_code.clone());
    let agent_service = AgentInvocationService::new(
        state.workspaces.clone(),
        state.variables.clone(),
        state.skills.clone(),
        state.agent_management.clone(),
        state.agent_runs.clone(),
        state.mcp.clone(),
        state.event_bus.clone(),
        state.agent_model_client.clone(),
        state.agent_tool_registry.clone(),
        state.runtime_http_client.clone(),
    )
    .with_framework_host(state.agent_framework.clone())
    .with_assistant_work_context(state.assistants.clone())
    .with_directory_inspector(Some(std::sync::Arc::new(
        crate::adapters::outbound::application_directory::GitApplicationDirectoryInspector,
    )))
    .with_short_term_memory(state.short_term_memory.clone())
    .with_active_runs(state.active_runs.clone())
    .with_prompt_service(state.prompts.clone())
    .with_profiles(state.profiles.clone())
    .with_navigation(state.navigation.clone())
    .with_auto_model_route(auto_model_route, auto_model_router);
    let agent_service = match state.session_time_zone(&session) {
        Some(time_zone) => agent_service.with_time_zone(time_zone),
        None => agent_service,
    };
    let sink = Arc::new(|_event: ModelStreamEvent| {});

    let llm_runtime = state.llm_runtime.clone();
    let a2ui_action_id = request.a2ui_action_id.clone();
    let a2ui_host = state.agent_framework.clone();
    let assistants = state.assistants.clone();
    let (admitted, admission) = tokio::sync::oneshot::channel();
    let run_task = AuthHolder::spawn(async move {
        let result = chats
            .send_streamed_message(
                &session_code_for_task,
                request,
                SendMessageContext {
                    resolved_model,
                    user_code,
                    locale: Some(auth.locale.clone()),
                    llm_runtime: (!background).then_some(llm_runtime),
                    agent: agent_service,
                },
                background.then_some(&agui_stream),
                SendStreamParams {
                    sink: Some(sink),
                    admission_signal: background.then_some(admitted),
                    goal_resume,
                },
            )
            .await;
        if let Some((task_code, execution_code)) = task_execution_record {
            let completion = match &result {
                Ok(result) => tasks.finish_task_execution(
                    &task_code,
                    &execution_code,
                    crate::domain::task::TaskExecutionStatus::Success,
                    Some(result.run.final_output.clone()),
                ),
                Err(error) => tasks.finish_task_execution(
                    &task_code,
                    &execution_code,
                    crate::domain::task::TaskExecutionStatus::Failed,
                    Some(chat_send_error_message(error, stream_locale)),
                ),
            };
            if let Err(error) = completion {
                tracing::error!("task execution {task_code} result persistence failed: {error:?}");
            }
        }
        let completion = match result {
            Ok(result) => {
                if result.session.source_code.as_deref().is_some_and(|source| source.starts_with("__assistant:"))
                    && result.run.status == "COMPLETED"
                {
                    match assistants.resolve_awaiting_input(&session_code_for_task, &result.run.final_output) {
                        Ok(()) => ChatStreamCompletion::Success(Box::new(result)),
                        Err(error) => ChatStreamCompletion::Error { code: "101031004".into(), message: super::error_messages::message("101031004", &error.to_string(), stream_locale) },
                    }
                } else {
                    ChatStreamCompletion::Success(Box::new(result))
                }
            },
            Err(error) => match &error {
                ChatSendError::Agent(
                    agent_error @ (crate::application::agent::AgentInvocationError::ModelFailed(_)
                    | crate::application::agent::AgentInvocationError::ToolFailed(_)
                    | crate::application::agent::AgentInvocationError::RuntimeFailed(_)
                    | crate::application::agent::AgentInvocationError::RuntimeNotStarted(_)
                    | crate::application::agent::AgentInvocationError::EmptyFinalOutput(_)),
                ) if !agent_error.message().trim().is_empty() => ChatStreamCompletion::Error {
                    code: "AGENT_RUN_FAILED".to_string(),
                    message: agent_error.message(),
                },
                _ => {
                    let code = chat_send_error_code(&error).to_string();
                    let message = chat_send_error_message(&error, stream_locale);
                    ChatStreamCompletion::Error { code, message }
                }
            },
        };
        let mut done_payload = completion.payload(&session_code_for_task, &run_code_for_task, stream_locale);
        if let Some(id)=a2ui_action_id {
            done_payload.data["productCompletion"]=json!(true);
            if let Ok(framework)=a2ui_host.storage_framework().await
                && let Ok(services)=framework.services()
                    && let Some(service)=services.get::<eliteforge_agent_official_plugin_a2ui::A2uiService>()
                        && let Err(error)=service.complete_action(&session_code_for_task,&id,done_payload.data.clone()).await {
                            done_payload.data["productCompletionError"]=json!({"code":"101031004","message":super::error_messages::message("101031004", "", stream_locale)});
                            let _ = error;
                        }
        }
        let _ = completion_sender.send(done_payload).await;
    });

    if background && admission.await.is_err() {
        let completion = completion_receiver.recv().await;
        if is_goal_resume {
            let data = completion.map(|payload| payload.data).unwrap_or_default();
            return Err((StatusCode::CONFLICT, Json(ApiResponse::<EmptyData>::error(
                "CHAT_GOAL_RESUME_REJECTED",
                data["message"].as_str().map(str::to_owned).unwrap_or_else(||
                    super::error_messages::message("101031004", "", stream_locale)),
            ))).into_response());
        }
    }
    Ok(StartedChatRun {
        run_code,
        supports_steer,
        initial_cursor,
        run_task,
        completion_receiver,
        stream_locale,
    })
}

pub(crate) async fn stream_message_command(
    state: AppState,
    auth: RequestAuthContext,
    session_code: String,
    request: SendChatMessageCommand,
) -> Response {
    let StartedChatRun {
        run_code,
        supports_steer,
        initial_cursor,
        run_task,
        mut completion_receiver,
        stream_locale,
    } = match start_chat_run(&state, auth, session_code.clone(), request, false, None).await {
        Ok(run) => run,
        Err(response) => return response,
    };
    let agui_stream = state.agent_presentation.clone();
    let forwarding_gate = ChatStreamForwardingGate::new();
    let stream_key = session_code.clone();
    let stream_run_code = run_code.clone();
    let stream_service = agui_stream.clone();
    let lifecycle_guard = ChatStreamLifecycleGuard::new(
        run_task,
        forwarding_gate,
        stream_service.clone(),
        stream_key.clone(),
        stream_run_code.clone(),
    );
    let session_notify = stream_service.session_notify(&stream_key).ok();
    let transient_mode = stream_service.records_transient_protocol();
    let stream = async_stream::stream! {
        let mut lifecycle_guard = lifecycle_guard;
        let mut router = ChatStreamRouter::new(
            stream_key.clone(),
            stream_run_code.clone(),
            supports_steer,
            stream_locale,
        );
        let mut completion: Option<ChatSsePayload> = None;
        let mut replay_read_stalled = false;
        let mut replay_cursor: Option<u64> = if transient_mode { initial_cursor } else { None };
        loop {
            // Register notification BEFORE reading the buffer so no wakeup is missed
            // between an empty read and entering tokio::select!.
            let notified = session_notify.as_ref().map(|notify| notify.notified());
            tokio::pin!(notified);
            if let Some(notified) = notified.as_mut().as_pin_mut() {
                notified.enable();
            }

            let mut made_progress = false;
            if transient_mode {
                match stream_service.protocol_frames_since(&stream_key, replay_cursor) {
                    Ok(batch) => {
                        if let Some(next) = batch.next_cursor {
                            replay_cursor = Some(next);
                        }
                        if let Some(event) = router.check_batch_gaps(&stream_service, &batch) {
                            yield Ok::<Event, Infallible>(event);
                        }
                        if !batch.frames.is_empty() {
                            made_progress = true;
                            for event in router.route_transient_frames(batch.frames) {
                                yield Ok::<Event, Infallible>(event);
                            }
                        }
                    }
                    Err(_) => {
                        if let Some(event) = router.mark_read_incomplete() {
                            yield Ok::<Event, Infallible>(event);
                        }
                    }
                }
            } else if !replay_read_stalled {
                let (events, cursor, stalled) = read_protocol_with_deadline(
                    stream_service.clone(),
                    stream_key.clone(),
                    replay_cursor,
                    Duration::from_secs(5),
                )
                .await;
                if let Some(next) = cursor {
                    replay_cursor = Some(next);
                }
                replay_read_stalled |= stalled;
                match events {
                    Ok(events) => {
                        let (emitted, progressed) = router.route_durable_events(events);
                        made_progress = progressed;
                        for event in emitted {
                            yield Ok::<Event, Infallible>(event);
                        }
                    }
                    Err(_) => {
                        if let Some(event) = router.mark_read_incomplete() {
                            yield Ok::<Event, Infallible>(event);
                        }
                    }
                }
            }

            if let Some(done) = completion.take() {
                if transient_mode && made_progress {
                    completion = Some(done);
                    continue;
                }
                let payload = router.finish_completion(done);
                lifecycle_guard.complete();
                yield Ok::<Event, Infallible>(payload.event());
                break;
            }

            if made_progress {
                let (received, unavailable) = poll_product_completion(
                    &mut completion_receiver,
                    &stream_key,
                    &stream_run_code,
                    stream_locale,
                );
                if unavailable {
                    router.presentation_incomplete = true;
                    stream_service.mark_incomplete(
                        &stream_key,
                        "product completion acknowledgment is unavailable",
                    );
                }
                completion = received;
                continue;
            }

            tokio::select! {
                _ = async {
                    match notified.as_mut().as_pin_mut() {
                        Some(n) => n.await,
                        None => std::future::pending::<()>().await,
                    }
                } => {}
                received = completion_receiver.recv() => {
                    match received {
                        Some(done) => {
                            completion = Some(done);
                        }
                        None => {
                            router.presentation_incomplete = true;
                            stream_service.mark_incomplete(
                                &stream_key,
                                "product completion acknowledgment is unavailable",
                            );
                            completion = Some(completion_channel_closed_payload(
                                &stream_key,
                                &stream_run_code,
                                stream_locale,
                            ));
                        }
                    }
                }
            }
        }
    };

    Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

struct ChatStreamRouter {
    stream_key: String,
    stream_run_code: String,
    supports_steer: bool,
    locale: SupportedLocale,
    seen: BTreeSet<String>,
    native_terminals: std::collections::BTreeMap<String, crate::domain::agent::AgentAguiProtocolEvent>,
    routed_child_runs: BTreeSet<String>,
    continuation_seen: bool,
    presentation_incomplete: bool,
}

impl ChatStreamRouter {
    fn new(
        stream_key: String,
        stream_run_code: String,
        supports_steer: bool,
        locale: SupportedLocale,
    ) -> Self {
        Self {
            stream_key,
            stream_run_code,
            supports_steer,
            locale,
            seen: BTreeSet::new(),
            native_terminals: std::collections::BTreeMap::new(),
            routed_child_runs: BTreeSet::new(),
            continuation_seen: false,
            presentation_incomplete: false,
        }
    }

    fn mark_read_incomplete(&mut self) -> Option<Event> {
        if self.presentation_incomplete {
            return None;
        }
        self.presentation_incomplete = true;
        Some(incomplete_presentation_event(
            &self.stream_key,
            &self.stream_run_code,
            self.locale,
        ))
    }

    fn check_batch_gaps(
        &mut self,
        stream_service: &crate::application::agent::AgentAguiStreamService,
        batch: &crate::application::agent::ProtocolFrameReadBatch,
    ) -> Option<Event> {
        let has_oversized = batch.oversized_drops.iter().any(|drop| {
            drop.meta.run_id.is_none()
                || meta_belongs_to_invocation_tree(
                    &drop.meta,
                    &self.stream_run_code,
                    &self.routed_child_runs,
                )
        });
        if (!batch.evicted_gap && !has_oversized) || self.presentation_incomplete {
            return None;
        }
        self.presentation_incomplete = true;
        stream_service.mark_incomplete(
            &self.stream_key,
            if has_oversized {
                "protocol frame exceeds replay buffer capacity"
            } else {
                "presentation replay cursor was evicted"
            },
        );
        Some(incomplete_presentation_event(
            &self.stream_key,
            &self.stream_run_code,
            self.locale,
        ))
    }

    fn resolve_routes_and_continuation<'a>(
        &mut self,
        items: &[(&'a str, &'a crate::application::agent::ProtocolFrameMeta)],
    ) -> Option<Event> {
        loop {
            let before = self.routed_child_runs.len();
            for (sse_event, meta) in items {
                if meta_belongs_to_invocation_tree(
                    meta,
                    &self.stream_run_code,
                    &self.routed_child_runs,
                ) && matches!(
                    *sse_event,
                    "SUBAGENT_STARTED" | "SUBAGENT_FINISHED" | "SUBAGENT_ERROR"
                ) && let Some(child) = meta.subagent_run_id.as_deref()
                {
                    self.routed_child_runs.insert(child.to_owned());
                }
            }
            if self.routed_child_runs.len() == before {
                break;
            }
        }
        let has_continuation = items.iter().any(|(_, meta)| {
            meta.parent_product_run_code.as_deref() == Some(self.stream_run_code.as_str())
        });
        if has_continuation && !self.continuation_seen {
            self.continuation_seen = true;
            if let Some(terminal) = self.native_terminals.get(&self.stream_run_code) {
                return Some(
                    ChatSsePayload::agui(
                        terminal.sse_event.clone(),
                        terminal.data.clone(),
                        self.locale,
                    )
                    .event(),
                );
            }
        }
        None
    }

    fn route_boundary_or_event(
        &mut self,
        meta: &crate::application::agent::ProtocolFrameMeta,
        event: crate::domain::agent::AgentAguiProtocolEvent,
    ) -> Option<Event> {
        if event.sse_event == "RUN_ERROR" && !meta.is_native_terminal {
            self.presentation_incomplete = true;
            return Some(ChatSsePayload::agui(event.sse_event, event.data, self.locale).event());
        }
        if meta.is_native_terminal {
            let product_run = meta
                .run_id
                .as_deref()
                .unwrap_or(&self.stream_run_code)
                .to_owned();
            let emitted = (self.continuation_seen || product_run != self.stream_run_code).then(|| {
                ChatSsePayload::agui(event.sse_event.clone(), event.data.clone(), self.locale)
                    .event()
            });
            self.native_terminals.insert(product_run, event);
            return emitted;
        }
        let data = run_started_with_supports_steer(&event.sse_event, event.data, self.supports_steer);
        Some(ChatSsePayload::agui(event.sse_event, data, self.locale).event())
    }

    fn route_transient_frames(
        &mut self,
        frames: Vec<Arc<crate::application::agent::SharedProtocolFrame>>,
    ) -> Vec<Event> {
        let mut out = Vec::with_capacity(frames.len());
        let route_items: Vec<(&str, &crate::application::agent::ProtocolFrameMeta)> = frames
            .iter()
            .map(|frame| (frame.sse_event.as_ref(), &frame.meta))
            .collect();
        if let Some(terminal_event) = self.resolve_routes_and_continuation(&route_items) {
            out.push(terminal_event);
        }
        for frame in frames {
            if !meta_belongs_to_invocation_tree(
                &frame.meta,
                &self.stream_run_code,
                &self.routed_child_runs,
            ) {
                continue;
            }
            let Some(key) = frame.meta.event_id.as_ref() else {
                self.presentation_incomplete = true;
                continue;
            };
            if !self.seen.insert(key.clone()) {
                continue;
            }
            if frame.boundary_data.is_some() {
                if let Some(event) =
                    self.route_boundary_or_event(&frame.meta, frame.to_protocol_event())
                {
                    out.push(event);
                }
                continue;
            }
            out.push(
                Event::default()
                    .event(frame.sse_event.as_ref())
                    .data(frame.encoded_json.as_ref()),
            );
        }
        out
    }

    fn route_durable_events(
        &mut self,
        events: Vec<crate::domain::agent::AgentAguiProtocolEvent>,
    ) -> (Vec<Event>, bool) {
        let mut out = Vec::new();
        let mut progressed = false;
        let metas: Vec<crate::application::agent::ProtocolFrameMeta> = events
            .iter()
            .map(|event| crate::application::agent::extract_frame_meta(&event.sse_event, &event.data))
            .collect();
        let route_items: Vec<(&str, &crate::application::agent::ProtocolFrameMeta)> = events
            .iter()
            .zip(metas.iter())
            .map(|(event, meta)| (event.sse_event.as_str(), meta))
            .collect();
        if let Some(terminal_event) = self.resolve_routes_and_continuation(&route_items) {
            out.push(terminal_event);
        }
        for (event, meta) in events.into_iter().zip(metas) {
            if !meta_belongs_to_invocation_tree(
                &meta,
                &self.stream_run_code,
                &self.routed_child_runs,
            ) {
                continue;
            }
            let Some(key) = meta.event_id.as_ref() else {
                self.presentation_incomplete = true;
                continue;
            };
            if !self.seen.insert(key.clone()) {
                continue;
            }
            progressed = true;
            if let Some(sse_event) = self.route_boundary_or_event(&meta, event) {
                out.push(sse_event);
            }
        }
        (out, progressed)
    }

    fn finish_completion(mut self, done: ChatSsePayload) -> ChatSsePayload {
        let actual_run = done
            .data
            .get("runId")
            .and_then(Value::as_str)
            .unwrap_or(&self.stream_run_code);
        let native_terminal = self.native_terminals.remove(actual_run).or_else(|| {
            if done.data.get("code").and_then(Value::as_str)
                == Some("CHAT_STREAM_COMPLETION_UNAVAILABLE")
            {
                self.native_terminals
                    .into_values()
                    .max_by_key(|event| event.data.get("timestamp").and_then(Value::as_i64).unwrap_or(0))
            } else {
                None
            }
        });
        product_completion_payload(
            native_terminal,
            done,
            self.presentation_incomplete,
            self.locale,
        )
    }
}

fn incomplete_presentation_event(
    stream_key: &str,
    stream_run_code: &str,
    locale: SupportedLocale,
) -> Event {
    ChatSsePayload::agui(
        "CUSTOM",
        json!({
            "type": "CUSTOM",
            "name": "tron.presentation.incomplete",
            "value": {"code": "AGENT_AGUI_REPLAY_INCOMPLETE"},
            "threadId": stream_key,
            "runId": stream_run_code,
        }),
        locale,
    )
    .event()
}

pub(crate) fn run_started_with_supports_steer(
    sse_event: &str,
    mut data: Value,
    supports_steer: bool,
) -> Value {
    if sse_event == "RUN_STARTED"
        && let Some(object) = data.as_object_mut()
    {
        object.insert("supportsSteer".to_string(), Value::Bool(supports_steer));
    }
    data
}

/// Product result decoration, not a protocol lifecycle generator. When presentation
/// terminated early, the independently completed execution still reports its real outcome.
// Output failures do not replace the last authoritative native execution outcome.
fn product_completion_payload(
    native: Option<crate::domain::agent::AgentAguiProtocolEvent>,
    mut completion: ChatSsePayload,
    incomplete: bool,
    locale: SupportedLocale,
) -> ChatSsePayload {
    if let Some(object) = completion.data.as_object_mut() {
        object.insert("productCompletion".into(), json!(true));
    }
    if let Some(native) = native {
        if completion.data.get("code").and_then(Value::as_str)
            == Some("CHAT_STREAM_COMPLETION_UNAVAILABLE")
        {
            let mut data = native.data;
            if let Some(object) = data.as_object_mut() {
                object.insert("productCompletion".into(), json!(true));
                object.insert("presentationIncomplete".into(), json!(true));
                object.insert("productCompletionError".into(), json!({"code":"CHAT_STREAM_COMPLETION_UNAVAILABLE","message":t!("error.chat.product_completion_unavailable", locale = locale)}));
            }
            return ChatSsePayload::agui(native.sse_event, data, locale);
        }
        let output_failed = native
            .data
            .get("code")
            .and_then(Value::as_str)
            .is_some_and(|code| code.starts_with("AGUI_"));
        if !output_failed
            && (completion.event_name == native.sse_event || native.sse_event == "RUN_ERROR")
        {
            let mut data = native.data;
            if let Some(object) = data.as_object_mut() {
                if let Some(result) = completion.data.get("result") {
                    object.insert("result".into(), result.clone());
                }
                // Native failures carry the same diagnostic as persisted history.
                // Product completion only settles the HTTP request; its localized
                // generic error must not erase the native failure code/message.
                // Enrich interrupt metadata with product question IDs, retaining native
                // interaction records in the result rather than reconstructing execution.
                if native.sse_event == "RUN_FINISHED"
                    && let Some(outcome) = completion.data.get("outcome").filter(|outcome| {
                        outcome.get("type").and_then(Value::as_str) == Some("interrupt")
                    }) {
                        object.insert("outcome".into(), outcome.clone());
                    }
                object.insert("productCompletion".into(), json!(true));
                object.insert("presentationIncomplete".into(), json!(incomplete));
            }
            return ChatSsePayload::agui(native.sse_event, data, locale);
        }
        if let Some(object) = completion.data.as_object_mut() {
            object.insert("metadata".into(), json!({"nativeTerminal": native.data}));
        }
    }
    if let Some(object) = completion.data.as_object_mut() {
        object.insert("presentationIncomplete".into(), json!(incomplete));
    }
    completion
}

async fn ensure_native_resume(
    state: &AppState,
    session_code: &str,
    resume: &[crate::application::chat::ChatResumeEntry],
) -> Result<Option<eliteforge_agent_core::RunId>, Response> {
    use crate::application::agent::framework_runtime::NativeResumeError;
    use crate::domain::agent::AgentError;
    match state
        .agent_framework
        .validate_native_resume(session_code, resume)
        .await
    {
        Ok(run) => Ok(run),
        Err(NativeResumeError::Response(AgentError::AwaitingUserInput)) => {
            Err(chat_error_response(ChatError::UserInputPending))
        }
        Err(NativeResumeError::Response(AgentError::InvalidConfiguration(_))) => {
            Err(chat_error_response(ChatError::UserInputAnswerInvalid(
                "invalid native interaction response".into(),
            )))
        }
        Err(NativeResumeError::Response(AgentError::SessionBusy(session))
            | NativeResumeError::Runtime(AgentError::SessionBusy(session))) => {
            Err(chat_send_error_response(ChatSendError::Agent(
                crate::application::agent::AgentInvocationError::SessionBusy(session),
            )))
        }
        Err(NativeResumeError::Response(AgentError::Cancelled)
            | NativeResumeError::Runtime(AgentError::Cancelled)) => Err(chat_send_error_response(ChatSendError::Agent(
            crate::application::agent::AgentInvocationError::RunStopped,
        ))),
        Err(NativeResumeError::Runtime(error) | NativeResumeError::Response(error)) => {
            tracing::error!(%session_code, %error, "native interaction runtime failed");
            Err(chat_send_error_response(ChatSendError::Agent(
                crate::application::agent::AgentInvocationError::RuntimeFailed(error.to_string()),
            )))
        }
    }
}

fn completion_channel_closed_payload(
    session_code: &str,
    run_code: &str,
    locale: SupportedLocale,
) -> ChatSsePayload {
    let message = t!("error.chat.product_completion_unavailable", locale = locale).into_owned();
    ChatSsePayload::agui(
        "RUN_ERROR",
        json!({
            "type":"RUN_ERROR","threadId":session_code,"runId":run_code,
            "code":"CHAT_STREAM_COMPLETION_UNAVAILABLE","message":message,
            "presentationIncomplete":true,
            "productCompletionError":{"code":"CHAT_STREAM_COMPLETION_UNAVAILABLE","message":message},
        }),
        locale,
    )
}



fn poll_product_completion(
    receiver: &mut tokio::sync::mpsc::Receiver<ChatSsePayload>,
    session_code: &str,
    run_code: &str,
    locale: SupportedLocale,
) -> (Option<ChatSsePayload>, bool) {
    match receiver.try_recv() {
        Ok(completion) => (Some(completion), false),
        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => (None, false),
        Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => (
            Some(completion_channel_closed_payload(session_code, run_code, locale)),
            true,
        ),
    }
}

/// One blocked SQLite read may outlive its acknowledgment deadline. Never start
/// another reader behind it; the caller continues polling native execution completion.
async fn read_protocol_with_deadline(
    service: crate::application::agent::AgentAguiStreamService,
    session: String,
    cursor: Option<u64>,
    deadline: Duration,
) -> (
    Result<
        Vec<crate::domain::agent::AgentAguiProtocolEvent>,
        crate::application::agent::AgentAguiStreamError,
    >,
    Option<u64>,
    bool,
) {
    let reader = service.clone();
    let stream_key = session.clone();
    match tokio::time::timeout(
        deadline,
        tokio::task::spawn_blocking(move || reader.protocol_events_since(&stream_key, cursor)),
    )
    .await
    {
        Ok(Ok(Ok((events, cursor)))) => (Ok(events), cursor, false),
        Ok(Ok(Err(error))) => (Err(error), None, false),
        _ => {
            service.mark_incomplete(
                &session,
                "presentation replay read acknowledgment unavailable",
            );
            (
                Err(
                    crate::application::agent::AgentAguiStreamError::ReplayReadFailed(
                        "presentation replay read acknowledgment unavailable".into(),
                    ),
                ),
                None,
                true,
            )
        }
    }
}

fn meta_belongs_to_invocation_tree(
    meta: &crate::application::agent::ProtocolFrameMeta,
    product_run: &str,
    children: &std::collections::BTreeSet<String>,
) -> bool {
    meta.run_id.as_deref() == Some(product_run)
        || meta.parent_product_run_code.as_deref() == Some(product_run)
        || meta
            .framework_run_id
            .as_deref()
            .is_some_and(|run| children.contains(run))
}
