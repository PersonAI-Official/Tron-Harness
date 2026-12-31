pub async fn list_session_groups(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Query(query): Query<ChatSessionQuery>,
) -> Response {
    let Some(workspace_code) = normalized_required(query.workspace_code.clone()) else {
        return chat_error_response(ChatError::WorkspaceRequired);
    };

    match state.chats.list_session_groups(ChatSessionQuery {
        workspace_code: Some(workspace_code),
        source_type: query.source_type,
    }) {
        Ok(groups) => Json(ApiResponse::success(groups)).into_response(),
        Err(error) => chat_error_response(error),
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionChangeSsePayload {
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<crate::application::chat::ChatSessionChangeKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    run_code: Option<String>,
}

fn session_groups_sse_event(payload: SessionChangeSsePayload) -> Event {
    let data = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_owned());
    Event::default().event("session-groups-changed").data(data)
}

pub async fn session_groups_events(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Query(query): Query<ChatSessionQuery>,
) -> Response {
    let Some(workspace_code) = normalized_required(query.workspace_code) else {
        return chat_error_response(ChatError::WorkspaceRequired);
    };
    let mut receiver = state.chats.subscribe_session_changes();
    let stream = async_stream::stream! {
        // Refresh on every connection, including reconnects after a missed change.
        yield Ok::<_, std::convert::Infallible>(session_groups_sse_event(
            SessionChangeSsePayload {
                reason: Some("connected"),
                workspace_code: Some(workspace_code.clone()),
                session_code: None,
                kind: None,
                run_code: None,
            },
        ));
        loop {
            match receiver.recv().await {
                Ok(change) => {
                    if !change.workspace_code.is_empty() && change.workspace_code == workspace_code {
                        yield Ok(session_groups_sse_event(SessionChangeSsePayload {
                            reason: None,
                            workspace_code: Some(change.workspace_code),
                            session_code: change.session_code,
                            kind: Some(change.kind),
                            run_code: change.run_code,
                        }));
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    yield Ok(session_groups_sse_event(SessionChangeSsePayload {
                        reason: Some("lagged"),
                        workspace_code: Some(workspace_code.clone()),
                        session_code: None,
                        kind: None,
                        run_code: None,
                    }));
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(20)))
        .into_response()
}

pub async fn restore_session(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
) -> Response {
    match state.chats.restore_session(&session_code) {
        Ok(session) => Json(ApiResponse::protocol_success(
            super::response::ArchivedSessionResponse::from(session),
        ))
        .into_response(),
        Err(error) => chat_error_response(error),
    }
}

pub async fn create_session(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    headers: axum::http::HeaderMap,
    Json(request): Json<CreateChatSessionCommand>,
) -> Response {
    if normalized_required(request.workspace_code.clone()).is_none() {
        return chat_error_response(ChatError::WorkspaceRequired);
    };

    // R2-P1-1: `X-Tron-Capability-Pack` is a host-verified binding (the global
    // capability guard already validated the header and pack activity). Pass
    // it into the service so a pack-originated request can only create a
    // `PACK_PAGE` session owned by that same pack.
    let capability_pack_id = headers
        .get(crate::application::capability::route_permissions::CAPABILITY_PACK_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);

    match state.chats.create_session_for_capability_pack(
        request,
        Some(auth.user().user_code.clone()),
        capability_pack_id.as_deref(),
    ) {
        Ok(session) => (StatusCode::CREATED, Json(ApiResponse::success(session))).into_response(),
        Err(error) => chat_error_response(error),
    }
}

pub async fn archive_session(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
) -> Response {
    match state.chats.stop_and_archive_session(&session_code).await {
        Ok(session) => {
            state
                .agent_framework
                .stop_all_session_command_tasks(&session_code)
                .await;
            Json(ApiResponse::success(session)).into_response()
        }
        Err(error) => chat_error_response(error),
    }
}

pub async fn delete_session(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
) -> Response {
    match state.chats.stop_and_delete_session(&session_code).await {
        Ok(_) => {
            state
                .agent_framework
                .stop_all_session_command_tasks(&session_code)
                .await;
            Json(ApiResponse::protocol_success(EmptyData {})).into_response()
        }
        Err(error) => chat_error_response(error),
    }
}

pub async fn upload_session_attachment(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(session_code): Path<String>,
    request: Result<Multipart, MultipartRejection>,
) -> Response {
    let locale = SupportedLocale::from_raw(&auth.locale);
    let multipart = match request {
        Ok(request) => request,
        Err(error) => return chat_attachment_request_error(error.status(), locale),
    };
    let maximum = state.resources.max_chat_session_attachment_bytes();
    let form = match parse_session_attachment_form(multipart, maximum).await {
        Ok(form) => form,
        Err(error) => return chat_attachment_form_error_response(error, locale),
    };
    let chats = state.chats.clone();
    let result = tokio::task::spawn_blocking(move || {
        let mut file = form.file;
        file.seek(std::io::SeekFrom::Start(0))
            .map_err(|_| ChatError::StorageFailure)?;
        chats.store_session_attachment_from_reader(
            &session_code,
            ChatSessionAttachmentUploadCommand {
                kind: form.kind,
                summary: form.summary,
                metadata: form.metadata,
                file_name: form.file_name,
                content_type: form.content_type,
            },
            &mut file,
        )
    })
    .await;
    match result {
        Ok(Ok(attachment)) => {
            (StatusCode::CREATED, Json(ApiResponse::success(attachment))).into_response()
        }
        Ok(Err(error)) => chat_error_response(error),
        Err(_) => chat_error_response(ChatError::StorageFailure),
    }
}

#[derive(Debug, serde::Deserialize)]
pub struct SessionAttachmentContentQuery {
    #[serde(default)]
    pub disposition: Option<String>,
}

fn session_attachment_inline_allowed(content_type: &str) -> bool {
    matches!(
        content_type.trim().to_ascii_lowercase().as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    )
}

pub async fn download_session_attachment(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path((session_code, attachment_code)): Path<(String, String)>,
    Query(query): Query<SessionAttachmentContentQuery>,
) -> Response {
    let (record, bytes) = match state
        .chats
        .read_session_attachment(&session_code, &attachment_code)
    {
        Ok(result) => result,
        Err(error) => return chat_error_response(error),
    };
    let inline = query.disposition.as_deref() == Some("inline")
        && session_attachment_inline_allowed(&record.content_type);
    let mut response = Response::new(Body::from(bytes));
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_str(&record.content_type)
            .unwrap_or_else(|_| HeaderValue::from_static("application/octet-stream")),
    );
    response.headers_mut().insert(
        axum::http::header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let Ok(value) = HeaderValue::from_str(&record.byte_size.to_string()) {
        response.headers_mut().insert(CONTENT_LENGTH, value);
    }
    if let Ok(value) = chat_attachment_content_disposition(&record.file_name, inline) {
        response.headers_mut().insert(CONTENT_DISPOSITION, value);
    }
    response
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMessagesQuery {
    #[serde(default)]
    pub artifacts_actions: Option<String>,
}

fn parse_artifact_actions(value: Option<&str>) -> Option<Vec<crate::domain::chat::ArtifactAction>> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    let mut actions = Vec::new();
    for raw in value.split(',') {
        let action = match raw.trim() {
            "preview" => crate::domain::chat::ArtifactAction::Preview,
            "open" => crate::domain::chat::ArtifactAction::Open,
            "reveal" => crate::domain::chat::ArtifactAction::Reveal,
            "save" => crate::domain::chat::ArtifactAction::Save,
            _ => continue,
        };
        if !actions.contains(&action) {
            actions.push(action);
        }
    }
    if actions.is_empty() {
        None
    } else {
        Some(actions)
    }
}

pub async fn list_messages(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
    Query(query): Query<ListMessagesQuery>,
) -> Response {
    if state.chats.get_session(&session_code).is_err() {
        return chat_error_response(ChatError::SessionNotFound);
    }
    let actions = parse_artifact_actions(query.artifacts_actions.as_deref());
    match state
        .chats
        .list_messages_with_actions(&session_code, actions.as_deref())
    {
        Ok(messages) => Json(ApiResponse::success(messages)).into_response(),
        Err(error) => chat_error_response(error),
    }
}

pub async fn list_user_input_requests(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
) -> Response {
    match state.chats.list_user_input_requests(&session_code) {
        Ok(requests) => Json(ApiResponse::success(
            requests
                .into_iter()
                .map(ChatUserInputRequestResponse::from)
                .collect::<Vec<_>>(),
        ))
        .into_response(),
        Err(error) => chat_error_response(error),
    }
}

pub async fn answer_user_input(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path((session_code, request_code)): Path<(String, String)>,
    request: Result<Json<AnswerChatUserInputRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match request {
        Ok(request) => request,
        Err(error) => return steer_chat_message_request_rejection_response(error),
    };
    if let Err(error) = state.chats.get_session(&session_code) {
        return chat_error_response(error);
    }
    if let Err(error) = state.chats.ensure_session_writable(&session_code) {
        return chat_error_response(error);
    }
    if let Err(response) = ensure_no_active_run(&state, &session_code) {
        return *response;
    }
    let answers = request.answers.or_else(|| {
        request
            .resume
            .first()
            .and_then(|entry| entry.payload.get("answers"))
            .and_then(|value| serde_json::from_value(value.clone()).ok())
    });
    if eliteforge_agent_core::RunId::parse_str(&request_code).is_err() {
        return chat_error_response(ChatError::UserInputRequestNotFound);
    }
    if !request.resume.is_empty()
        && !request
            .resume
            .iter()
            .any(|entry| entry.interrupt_id == request_code)
    {
        return chat_error_response(ChatError::UserInputAnswerInvalid(
            "response identity does not match the interaction".into(),
        ));
    }
    let entries = if request.resume.is_empty() {
        match answers {
            Some(answers) => vec![crate::application::chat::ChatResumeEntry {
                interrupt_id: request_code,
                status: "resolved".into(),
                payload: json!({"answers":answers}),
            }],
            None => {
                return chat_error_response(ChatError::UserInputAnswerInvalid(
                    "interaction response is required".into(),
                ));
            }
        }
    } else {
        request.resume
    };
    let interaction_run = match ensure_native_resume(&state, &session_code, &entries).await {
        Ok(Some(run)) => run.to_string(),
        Ok(None) => return chat_error_response(ChatError::UserInputRequestNotFound),
        Err(response) => return response,
    };
    let history = match state.agent_runs.get_run(&interaction_run) {
        Ok(record) => record,
        Err(error) => {
            tracing::error!(%session_code, run_code = %interaction_run, ?error,
                "failed to load interaction run for answer submission");
            return chat_error_response(ChatError::StorageFailure);
        }
    };
    let mut command = match state.chats.native_resume_command(
        &session_code,
        entries,
        Some(history.model_code),
        history.reasoning_effort,
    ) {
        Ok(command) => command,
        Err(error) => return chat_error_response(error),
    };
    if request.client_capabilities.is_some() {
        command.client_capabilities = request.client_capabilities;
    }
    command.a2ui_metadata = request.a2ui_metadata;
    stream_message_command(state, auth, session_code, command).await
}

pub async fn patch_session(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Path(session_code): Path<String>,
    Json(request): Json<UpdateChatSessionCommand>,
) -> Response {
    match state.chats.update_session(&session_code, request) {
        Ok(session) => Json(ApiResponse::success(session)).into_response(),
        Err(error) => chat_error_response(error),
    }
}

/// Continue the conversation from one copied answer in a fresh session.
#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BranchChatSessionRequest {
    pub message_code: String,
}

pub async fn branch_session(
    State(state): State<AppState>,
    auth: RequestAuthContext,
    Path(session_code): Path<String>,
    request: Result<Json<BranchChatSessionRequest>, JsonRejection>,
) -> Response {
    let Json(request) = match request {
        Ok(request) => request,
        Err(error) => return steer_chat_message_request_rejection_response(error),
    };
    let message_code = request.message_code.trim().to_owned();
    if message_code.is_empty() {
        return chat_error_response(ChatError::MessageRequired);
    }
    match state
        .chats
        .branch_session(
            &session_code,
            &message_code,
            Some(auth.user().user_code.clone()),
        )
        .await
    {
        Ok(session) => (StatusCode::CREATED, Json(ApiResponse::success(session))).into_response(),
        Err(error) => chat_error_response(error),
    }
}

pub async fn reorder_sessions(
    State(state): State<AppState>,
    _auth: RequestAuthContext,
    Json(request): Json<ReorderChatSessionsRequest>,
) -> Response {
    match state
        .chats
        .reorder_sessions(&request.workspace_code, request.session_codes)
    {
        Ok(()) => Json(ApiResponse::protocol_success(EmptyData {})).into_response(),
        Err(error) => chat_error_response(error),
    }
}
