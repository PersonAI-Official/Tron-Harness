use crate::application::agent::framework_runtime::ToolFinished;
use crate::domain::agent::{AgentError, AgentRunContext, ToolObservation};
use crate::shared::event_bus::BusOutcome;

use super::super::TurnStateAdapter;
use super::ReactAgent;

impl ReactAgent {
    fn record_tool_observation_message(
        &self,
        turn_state: &mut TurnStateAdapter,
        observation: &ToolObservation,
        model_call_id: Option<String>,
    ) -> Result<crate::domain::agent::AgentMessage, AgentError> {
        Ok(turn_state.record_tool_observation(observation, model_call_id))
    }
}

// Product audit/persistence hooks. Framework owns invocation, scheduling,
// cancellation and durable tool identity; these hooks perform no dispatch.
impl ReactAgent {
    pub(crate) fn framework_tool_started(
        &self,
        context: &AgentRunContext,
        id: &str,
        name: &str,
        input: &serde_json::Value,
        batch: Option<&eliteforge_agent_core::ToolBatchItem>,
    ) -> Result<(), AgentError> {
        self.publish_tool(super::ToolAuditEvent {
            context,
            event_name: "agent.tool.selected",
            outcome: BusOutcome::Progress,
            summary: Some(name),
            tool_call_id: id,
            tool_name: name,
            tool_input: Some(input),
            tool_output: None,
            batch,
        })?;
        self.publish_tool(super::ToolAuditEvent {
            context,
            event_name: "agent.tool.started",
            outcome: BusOutcome::Started,
            summary: Some(name),
            tool_call_id: id,
            tool_name: name,
            tool_input: Some(input),
            tool_output: None,
            batch,
        })?;
        Ok(())
    }
    pub(crate) fn framework_tool_activity(
        &self,
        context: &AgentRunContext,
        id: &str,
        name: &str,
        line: &str,
    ) {
        // Blank lines remain in native progress and the complete tool result.
        if line.is_empty() {
            return;
        }
        let _ = self.publish_tool(super::ToolAuditEvent {
            context,
            event_name: "agent.tool.activity",
            outcome: BusOutcome::Progress,
            summary: Some("tool_activity"),
            tool_call_id: id,
            tool_name: name,
            tool_input: None,
            tool_output: Some(line),
            batch: None,
        });
    }
    pub(crate) fn framework_tool_finished(
        &self,
        input: ToolFinished<'_>,
    ) -> Result<crate::domain::agent::AgentMessage, AgentError> {
        let ToolFinished {
            context,
            turn,
            id,
            provider_id,
            observation,
            failed,
            batch,
        } = input;
        self.publish_tool(super::ToolAuditEvent {
            context: &*context,
            event_name: if failed {
                "agent.tool.failed"
            } else {
                "agent.tool.completed"
            },
            outcome: if failed {
                BusOutcome::Failure
            } else {
                BusOutcome::Completed
            },
            summary: Some(&observation.tool_name),
            tool_call_id: id,
            tool_name: &observation.tool_name,
            tool_input: None,
            tool_output: Some(&observation.output),
            batch,
        })?;
        let message = self.record_tool_observation_message(
            turn,
            &observation,
            Some(provider_id.into()),
        )?;
        self.publish_tool(super::ToolAuditEvent {
            context: &*context,
            event_name: "agent.observation.created",
            outcome: BusOutcome::Progress,
            summary: Some("observation_created"),
            tool_call_id: id,
            tool_name: &observation.tool_name,
            tool_input: None,
            tool_output: Some(&observation.output),
            batch,
        })?;
        context.observations.push(observation);
        Ok(message)
    }
}
