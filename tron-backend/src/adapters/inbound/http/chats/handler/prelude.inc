use std::{collections::BTreeSet, convert::Infallible, io::Seek, sync::Arc, time::Duration};

use crate::{
    adapters::inbound::http::auth::RequestAuthContext,
    app::AppState,
    application::{
        agent::{AgentInvocationService, generate_agent_run_code},
        chat::{
            ChatSendError,
            ChatSessionAttachmentUploadCommand, ChatSessionQuery, CreateChatSessionCommand,
            SendChatMessageCommand, SendMessageContext, SendStreamParams,
            SteerChatMessageCommand, UpdateChatSessionCommand,
        },
    },
    domain::{
        agent::{AgentRuntimeType, ModelStreamEvent},
        chat::ChatError,
    },
    response::{ApiResponse, EmptyData},
    shared::{auth_holder::AuthHolder, locale::SupportedLocale},
};
use axum::{
    Json,
    body::Body,
    extract::{
        DefaultBodyLimit, Multipart, Path, Query, State, multipart::MultipartRejection,
        rejection::JsonRejection,
    },
    http::{
        HeaderValue, StatusCode,
        header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_TYPE},
    },
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
};
use serde_json::{Value, json};
use tron_i18n::t;

use super::error_mapper::{
    chat_error_response, chat_error_response_for, chat_send_error_response,
    chat_steer_error_response, steer_chat_message_request_rejection_response,
};
use super::request::{
    AnswerChatUserInputRequest, ReorderChatSessionsRequest, SendChatMessageRequest,
    SteerChatMessageRequest, StreamChatMessageRequest,
};
use super::response::{ChatSteerResultResponse, ChatUserInputRequestResponse};
use super::stream_task::{ChatStreamForwardingGate, ChatStreamLifecycleGuard};
mod shared;
use shared::{ChatSsePayload, ChatStreamCompletion};
pub(crate) use shared::{
    chat_send_error_code, chat_send_error_message, normalized_required, prepare_send_model,
    resolve_chat_agent_runtime,
};
