use std::{collections::HashMap, time::Duration};

use serde_json::Value;
use tron_i18n::t;

use crate::{
    application::{
        llm::{LlmRuntimeError, LlmRuntimeService},
        prompt::PromptService,
    },
    domain::{
        chat::{ChatSession, ChatSessionSourceType},
        prompt::PromptRuntimeProvider,
    },
    shared::time::current_timestamp,
};

use super::service::ChatService;

pub(super) const DEFAULT_MANUAL_SESSION_TITLE: &str = "New chat";
pub(super) const DEFAULT_MAIN_AGENT_SESSION_TITLE: &str = "Main Agent";
const MAX_GENERATED_TITLE_CHARS: usize = 64;
const TITLE_GENERATION_TIMEOUT: Duration = Duration::from_secs(30);

impl ChatService {
    /// Generate and persist a session title.
    ///
    /// `locale` is the sending request's resolved locale. Title generation runs
    /// after the request returns, so the caller must hand it over explicitly;
    /// a missing locale follows Tron's documented default instead of the
    /// process-global rust-i18n locale.
    pub(super) async fn try_generate_manual_session_title(
        &self,
        session_code: &str,
        workspace_code: &str,
        user_message: &str,
        run_code: &str,
        locale: Option<String>,
        llm_runtime: LlmRuntimeService,
    ) {
        let locale =
            crate::shared::locale::SupportedLocale::from_request(locale.as_deref()).as_str();
        let Some(prompt) =
            manual_session_title_prompt(self.prompt_service.as_ref(), user_message, locale)
        else {
            self.publish_title_generation_failure(
                session_code,
                run_code,
                "TITLE_PROMPT_UNAVAILABLE",
                t!(
                    "agent_runtime.chat.title.prompt_unavailable",
                    locale = locale
                ),
            );
            return;
        };
        let preferred = match self
            .llm_router
            .as_ref()
            .ok_or_else(|| {
                t!(
                    "agent_runtime.chat.title.routing_unavailable",
                    locale = locale
                )
                .into_owned()
            })
            .and_then(|router| {
                router.route_text(workspace_code, Some("PERSON_AI:ROUTE:TextGenerationAuto"))
            }) {
            Ok(model) => model,
            Err(message) => {
                self.publish_title_generation_failure(
                    session_code,
                    run_code,
                    "LLM_MODEL_ROUTING_FAILED",
                    message,
                );
                return;
            }
        };
        let title = match generate_title(&llm_runtime, vec![preferred], &prompt, locale).await {
            Ok(title) => title,
            Err((code, message)) => {
                self.publish_title_generation_failure(session_code, run_code, code, message);
                return;
            }
        };
        let Ok(session) = self.repository().get_session(session_code) else {
            self.publish_title_generation_failure(
                session_code,
                run_code,
                "TITLE_PERSISTENCE_FAILED",
                t!(
                    "agent_runtime.chat.title.session_read_failed",
                    locale = locale
                ),
            );
            return;
        };
        if !should_generate_manual_session_title(&session) {
            return;
        }
        let updated_at = current_timestamp();
        if self
            .repository()
            .update_session_title(session_code, &title, &updated_at)
            .is_err()
        {
            self.publish_title_generation_failure(
                session_code,
                run_code,
                "TITLE_PERSISTENCE_FAILED",
                t!(
                    "agent_runtime.chat.title.persistence_failed",
                    locale = locale
                ),
            );
        } else {
            self.notify_session_event(
                &session,
                super::service::ChatSessionChangeKind::MetadataChanged,
                None,
            );
        }
    }

    fn publish_title_generation_failure(
        &self,
        session_code: &str,
        run_code: &str,
        code: &str,
        message: impl Into<String>,
    ) {
        let message = message.into();
        tracing::error!("session title generation failed for {session_code}: {code}: {message}");
        let _ = self.event_bus.publish(
            crate::shared::event_bus::BusEventDraft::agui(
                "agent.session_title_generation_failed",
                "chat.title_generation",
            )
            .subject("agent_run", run_code)
            .stream_key(session_code)
            .summary(message.clone())
            .outcome(crate::shared::event_bus::BusOutcome::Failure)
            .payload_field("sessionCode", session_code)
            .payload_field("runCode", run_code)
            .payload_field("code", code)
            .payload_field("message", message),
        );
    }
}

async fn generate_title(
    runtime: &LlmRuntimeService,
    candidates: Vec<crate::application::model::RuntimeModelConfig>,
    prompt: &str,
    locale: &str,
) -> Result<String, (&'static str, String)> {
    let mut failure = (
        "LLM_MODEL_UNAVAILABLE",
        t!(
            "agent_runtime.chat.title.model_unavailable",
            locale = locale
        )
        .into_owned(),
    );
    for mut config in candidates {
        // Keep the no-reasoning preference local to this title-generation call.
        // Providers that require reasoning may apply their own default; title parsing
        // removes any returned reasoning before persisting the result.
        config.disable_reasoning();
        let model_code = config.model_code.clone();
        let model_name = config.model_name.clone();
        let protocol = format!("{:?}", config.protocol);
        match tokio::time::timeout(
            TITLE_GENERATION_TIMEOUT,
            runtime.text_generation_call_with_config(config, prompt.into()),
        )
        .await
        {
            Ok(Ok(result)) => {
                if let Some(title) = normalize_generated_session_title(&result.output) {
                    return Ok(title);
                }
                failure = (
                    "TITLE_FORMAT_INVALID",
                    t!("agent_runtime.chat.title.format_invalid", locale = locale).into_owned(),
                );
            }
            Ok(Err(error)) => {
                tracing::error!(
                    model_code = %model_code,
                    model_name = %model_name,
                    protocol = %protocol,
                    "session title model call failed: {error}"
                );
                failure = (
                    title_generation_error_code(&error),
                    t!(
                        "agent_runtime.chat.title.upstream_failed",
                        locale = locale,
                        detail = error.to_string()
                    ),
                )
            }
            Err(_) => {
                tracing::error!(
                    model_code = %model_code,
                    model_name = %model_name,
                    protocol = %protocol,
                    "session title model call timed out"
                );
                failure = (
                    "LLM_UPSTREAM_TIMEOUT",
                    t!("agent_runtime.chat.title.upstream_timeout", locale = locale).into_owned(),
                )
            }
        }
    }
    Err(failure)
}

fn title_generation_error_code(error: &LlmRuntimeError) -> &'static str {
    match error {
        LlmRuntimeError::TextModelUnavailable => "LLM_MODEL_UNAVAILABLE",
        LlmRuntimeError::ModelResolutionFailed(_) => "LLM_MODEL_ROUTING_FAILED",
        LlmRuntimeError::ProviderFailed(_) => "LLM_UPSTREAM_FAILED",
        LlmRuntimeError::InvalidProviderResponse(_) => "LLM_RESPONSE_INVALID",
        _ => "LLM_TITLE_GENERATION_FAILED",
    }
}

pub(super) fn should_generate_manual_session_title(session: &ChatSession) -> bool {
    matches!(
        session.source_type,
        ChatSessionSourceType::Manual | ChatSessionSourceType::PackPage
    )
        && session.task_code.is_none()
        && is_default_session_title(&session.title)
}

fn is_default_session_title(title: &str) -> bool {
    // Older clients persisted the translated new-chat label as the title.
    [
        DEFAULT_MANUAL_SESSION_TITLE,
        DEFAULT_MAIN_AGENT_SESSION_TITLE,
        "新会话",
        "主智能体",
    ]
    .iter()
    .any(|default| title.trim().eq_ignore_ascii_case(default))
}

fn user_language_label(locale: &str) -> &str {
    match crate::shared::locale::SupportedLocale::from_request(Some(locale)) {
        crate::shared::locale::SupportedLocale::ZhCn => "Simplified Chinese",
        crate::shared::locale::SupportedLocale::EnUs => "English",
    }
}

fn manual_session_title_prompt(
    prompt_service: Option<&PromptService>,
    user_message: &str,
    locale: &str,
) -> Option<String> {
    let runtime_values = HashMap::from([
        (
            PromptRuntimeProvider::ChatUserMessage,
            Value::String(user_message.to_string()),
        ),
        (
            PromptRuntimeProvider::ChatUserLanguage,
            Value::String(user_language_label(locale).to_string()),
        ),
    ]);
    prompt_service?
        .runtime_prompt_text("chat.session-title", &runtime_values)
        .ok()?
}

fn normalize_generated_session_title(value: &str) -> Option<String> {
    let value = strip_title_reasoning(value)?;
    let first_line = value.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut title = first_line
        .trim_matches(|character: char| {
            character == '"'
                || character == '\''
                || character == '`'
                || character == '*'
                || character == '#'
                || character == '-'
                || character == ':'
                || character.is_whitespace()
        })
        .trim()
        .to_string();
    for prefix in ["Title:", "title:", "Chat title:", "chat title:"] {
        if let Some(stripped) = title.strip_prefix(prefix) {
            title = stripped.trim().to_string();
            break;
        }
    }
    title = title
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if title.is_empty() || is_default_session_title(&title) {
        return None;
    }
    if title.chars().count() > MAX_GENERATED_TITLE_CHARS {
        title = title.chars().take(MAX_GENERATED_TITLE_CHARS).collect();
        title = title.trim().to_string();
    }
    (!title.is_empty()).then_some(title)
}

fn strip_title_reasoning(mut remaining: &str) -> Option<String> {
    let mut output = String::new();
    let mut blocks = Vec::new();
    while let Some(start) = remaining.find('<') {
        if blocks.is_empty() {
            output.push_str(&remaining[..start]);
        }
        remaining = &remaining[start..];
        let Some(end) = remaining.find('>') else {
            // A truncated tag must not become a title either.
            return None;
        };
        let tag = remaining[1..end].trim().to_ascii_lowercase();
        let (closing, name) = match tag.strip_prefix('/') {
            Some(name) => (true, name),
            None => (false, tag.as_str()),
        };
        if matches!(name, "think" | "thinking" | "analysis" | "reasoning") {
            if closing {
                if blocks.pop().as_deref() != Some(name) {
                    return None;
                }
                if blocks.is_empty() {
                    output.push(' ');
                }
            } else {
                blocks.push(name.to_owned());
            }
        } else if blocks.is_empty() {
            output.push_str(&remaining[..=end]);
        }
        remaining = &remaining[end + 1..];
    }
    if !blocks.is_empty() {
        return None;
    }
    output.push_str(remaining);
    Some(output)
}
