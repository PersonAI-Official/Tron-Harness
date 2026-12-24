//! Native interaction validation remains authoritative; the host only maps product answers.
use super::super::NativeResumeError;
use super::{FrameworkHost, map_error};
use crate::{
    application::chat::ChatResumeEntry,
    domain::agent::{AgentError, AgentMessagePart, AgentRunContext},
};
use eliteforge_agent_core as fw;
use eliteforge_agent_framework::Agent;
use serde_json::Value;
impl FrameworkHost {
    /// Host-side continuation for a durable MRTR `InteractionRequest`.
    ///
    /// Returns the final tool output when the interaction carried an
    /// `mcp_elicitation` presentation and the resumed `tools/call` completed.
    /// See `McpService::resume_mrtr_interaction` for the framework-side reason.
    pub(super) async fn resume_mrtr_interaction(
        &self,
        context: &AgentRunContext,
        record: &fw::InteractionRecord,
        answer: &Value,
    ) -> Option<Value> {
        let presentation = record.request.presentation.as_ref()?;
        if presentation.get("kind").and_then(Value::as_str) != Some("mcp_elicitation") {
            return None;
        }
        let arguments = record.tool_call.as_ref()?.arguments.clone();
        let mcp = self.0.mcp.get()?;
        mcp.resume_mrtr_interaction(context, presentation, arguments, answer)
            .await
    }

    pub async fn pending_native_interactions(
        &self,
        session: &str,
    ) -> Result<Vec<fw::InteractionRecord>, AgentError> {
        let _admission = self.0.config_lock.lock().await;
        self.ensure_open()
            .map_err(AgentError::InvalidConfiguration)?;
        self.agent()
            .await
            .map_err(map_error)?
            .pending_interactions(session)
            .await
            .map_err(map_error)
    }
    /// Returns the validated interactions' logical run, not the latest owned run.
    pub(crate) async fn validate_native_resume(
        &self,
        session: &str,
        resume: &[ChatResumeEntry],
    ) -> Result<Option<fw::RunId>, NativeResumeError> {
        let pending = self
            .pending_native_interactions(session)
            .await
            .map_err(NativeResumeError::Runtime)?;
        if resume.is_empty() {
            if pending.is_empty() {
                return Ok(None);
            }
            return Err(AgentError::AwaitingUserInput.into());
        }
        let _admission = self.0.config_lock.lock().await;
        self.ensure_open()
            .map_err(|error| NativeResumeError::Runtime(AgentError::InvalidConfiguration(error)))?;
        let agent = self
            .agent()
            .await
            .map_err(map_error)
            .map_err(NativeResumeError::Runtime)?;
        let mut logical_run = None;
        let mut ids = std::collections::BTreeSet::new();
        let requested = resume
            .iter()
            .map(|entry| native_id(&entry.interrupt_id))
            .collect::<Result<Vec<_>, _>>()?;
        if requested.iter().any(|id| !ids.insert(*id)) {
            return Err(invalid("duplicate interaction response").into());
        }
        let records = agent
            .interactions(session, &requested)
            .await
            .map_err(map_error)?;
        for (entry, record) in resume.iter().zip(records) {
            if logical_run
                .replace(record.run_id)
                .is_some_and(|previous| previous != record.run_id)
            {
                return Err(invalid("responses belong to different logical runs").into());
            }
            let value = answer_value(&record.request, &entry.payload)?;
            validate_record_response(&record, value)?;
        }
        if let Some(run) = logical_run {
            ensure_waiting(&agent, session, run).await?;
        }
        Ok(logical_run)
    }
}
pub(super) fn native_id(value: &str) -> Result<fw::RunId, AgentError> {
    fw::RunId::parse_str(value).map_err(|_| invalid("invalid native interaction identity"))
}
pub(super) fn answer_value(
    request: &fw::InteractionRequest,
    payload: &Value,
) -> Result<Value, AgentError> {
    match request.kind {
        fw::InteractionKind::Approval { .. } if !payload.is_boolean() => {
            Err(invalid("approval response must be a boolean"))
        }
        fw::InteractionKind::Approval { .. } => Ok(payload.clone()),
        fw::InteractionKind::Input
            if request
                .presentation
                .as_ref()
                .is_some_and(|value| value["kind"] == "ask_user")
                && payload.get("answers").is_some_and(Value::is_array) =>
        {
            super::super::question::framework_answer(payload)
        }
        fw::InteractionKind::Input => Ok(payload.clone()),
    }
}
pub(super) fn answers_from_parts(
    parts: &[AgentMessagePart],
) -> Result<Vec<ChatResumeEntry>, AgentError> {
    let mut entries = Vec::new();
    for part in parts {
        if let AgentMessagePart::Context {
            kind,
            metadata: Some(metadata),
            ..
        } = part
        {
            if kind == "tron_interaction_response" {
                if let Some(values) = metadata.get("resume") {
                    entries.extend(
                        serde_json::from_value::<Vec<ChatResumeEntry>>(values.clone())
                            .map_err(|_| invalid("invalid native resume entries"))?,
                    );
                }
            }
        }
    }
    Ok(entries)
}
pub(super) async fn apply_answers(
    host: &FrameworkHost,
    context: &AgentRunContext,
    agent: &Agent,
    session: &str,
    entries: &[ChatResumeEntry],
    request: &mut fw::RunRequest,
) -> Result<(), AgentError> {
    let mut records = Vec::new();
    let mut logical_run = None;
    let mut ids = std::collections::BTreeSet::new();
    let requested = entries
        .iter()
        .map(|entry| native_id(&entry.interrupt_id))
        .collect::<Result<Vec<_>, _>>()?;
    if requested.iter().any(|id| !ids.insert(*id)) {
        return Err(invalid("duplicate interaction response"));
    }
    let native = agent
        .interactions(session, &requested)
        .await
        .map_err(map_error)?;
    for ((entry, id), record) in entries.iter().zip(requested).zip(native) {
        if logical_run
            .replace(record.run_id)
            .is_some_and(|previous| previous != record.run_id)
        {
            return Err(invalid("responses belong to different logical runs"));
        }
        let value = answer_value(&record.request, &entry.payload)?;
        validate_record_response(&record, value.clone())?;
        records.push((id, value, record));
    }
    if let Some(run) = logical_run {
        ensure_waiting(&agent, session, run).await?;
    }
    // Validate the whole batch before saving any answer. Native stores enforce answer CAS.
    for (id, mut value, record) in records {
        // Durable MRTR bridge: the react loop keeps the placeholder
        // `request_input` tool result and only appends the answer message, so
        // Tron resumes the remote call itself and attaches the final output to
        // that answer message for the model.
        if record.request.presentation.is_some()
            && let Some(result) = host.resume_mrtr_interaction(context, &record, &value).await
            && let Some(object) = value.as_object_mut()
        {
            object.insert("mcpToolResult".into(), result);
        }
        request.resume = agent
            .answer(session, id, value)
            .await
            .map_err(map_error)?
            .resume;
    }
    Ok(())
}
fn invalid(message: &str) -> AgentError {
    AgentError::InvalidConfiguration(message.into())
}
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

/// Saved answers have already passed native validation at their original timestamp.
/// Keep the SDK store's idempotent retry rule without extending a pending expiry.
pub(super) fn validate_record_response(
    record: &fw::InteractionRecord,
    value: Value,
) -> Result<(), AgentError> {
    let candidate = fw::InteractionResponse {
        interaction_id: record.request.id,
        value,
    };
    if let Some(previous) = &record.response {
        return if previous == &candidate {
            Ok(())
        } else {
            Err(invalid("interaction already has a different response"))
        };
    }
    record
        .request
        .validate_response(&candidate, now_ms())
        .map_err(map_error)
}

async fn ensure_waiting(agent: &Agent, session: &str, run: fw::RunId) -> Result<(), AgentError> {
    let checkpoint = agent.checkpoint(run).await.map_err(map_error)?;
    if checkpoint.session_id != session || checkpoint.status != fw::ExecutionStatus::Waiting {
        return Err(invalid("native interaction execution is no longer waiting"));
    }
    Ok(())
}
