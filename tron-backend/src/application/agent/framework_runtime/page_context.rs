//! Map persisted submission snapshots to the trailing execution context without
//! changing the authoritative conversation or its tool protocol identities.
use super::messages;
use crate::application::agent::page_context::is_snapshot;
use crate::domain::agent::{AgentMessagePart, AgentPageContext};
use eliteforge_agent_core as fw;

pub(super) fn project_value(
    history: &mut fw::ConversationSnapshot,
) -> Result<Option<AgentPageContext>, fw::AgentError> {
    let mut current: Option<AgentPageContext> = None;
    for message in &mut history.messages {
        if message.role != fw::Role::User {
            continue;
        }
        let mut source = messages::decode(message).map_err(fw::AgentError::InvalidConfiguration)?;
        // A new input without a snapshot clears the current location. Never
        // fall back to a former message, including after a steer or restart.
        let extracted = source.parts.iter().find_map(|part| {
            if !is_snapshot(part) {
                return None;
            }
            if let AgentMessagePart::Context {
                metadata: Some(metadata),
                ..
            } = part
            {
                serde_json::from_value::<AgentPageContext>(metadata.clone()).ok()
            } else {
                None
            }
        });
        current = extracted;
        if source.parts.iter().any(is_snapshot) {
            source.parts.retain(|part| !is_snapshot(part));
            message.content = messages::encode(&source)
                .map_err(fw::AgentError::InvalidConfiguration)?
                .content;
        }
    }
    Ok(current)
}
