use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentMessage {
    #[serde(default)]
    pub annotations: Vec<eliteforge_agent_core::MessageAnnotation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instruction_origin: Option<eliteforge_agent_core::InstructionOrigin>,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_group_id: Option<String>,
    pub parts: Vec<AgentMessagePart>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum AgentMessagePart {
    Text {
        text: String,
    },
    Reasoning {
        text: String,
    },
    ReasoningSummary {
        text: String,
    },
    ToolCall {
        call_id: Option<String>,
        tool_name: String,
        input: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input_error: Option<String>,
    },
    ToolResult {
        call_id: Option<String>,
        tool_name: String,
        output: String,
        #[serde(default)]
        externalized: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        metadata: Option<Value>,
    },
    Context {
        kind: String,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        metadata: Option<Value>,
    },
    Image {
        mime_type: String,
        data: String,
    },
    CompactionCheckpoint {
        summary: String,
        recent: String,
        source_start_seq: i64,
        source_end_seq: i64,
    },
}

impl AgentMessage {
    pub fn new(role: impl Into<String>, parts: Vec<AgentMessagePart>) -> Self {
        Self {
            role: role.into(),
            phase: None,
            output_group_id: None,
            annotations: Vec::new(),
            instruction_origin: None,
            parts,
        }
    }

    pub fn with_instruction_origin(
        mut self,
        origin: eliteforge_agent_core::InstructionOrigin,
    ) -> Self {
        self.instruction_origin = Some(origin);
        self
    }

    pub fn system(content: impl Into<String>) -> Self {
        Self::text("system", content)
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self::text("user", content)
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self::text("assistant", content)
    }

    pub fn tool(content: impl Into<String>) -> Self {
        let output = content.into();
        Self::new(
            "tool",
            vec![AgentMessagePart::ToolResult {
                call_id: None,
                tool_name: "unknown".into(),
                output,
                externalized: false,
                metadata: None,
            }],
        )
    }

    pub fn tool_with_call_id(
        content: impl Into<String>,
        tool_call_id: impl Into<String>,
        tool_output: impl Into<String>,
    ) -> Self {
        let output = tool_output.into();
        Self::new(
            "tool",
            vec![AgentMessagePart::ToolResult {
                call_id: Some(tool_call_id.into()),
                tool_name: tool_name_from_observation_text(&content.into()),
                output,
                externalized: false,
                metadata: None,
            }],
        )
    }

    pub fn tool_result(
        tool_name: impl Into<String>,
        call_id: Option<String>,
        output: impl Into<String>,
    ) -> Self {
        Self::new(
            "tool",
            vec![AgentMessagePart::ToolResult {
                call_id,
                tool_name: tool_name.into(),
                output: output.into(),
                externalized: false,
                metadata: None,
            }],
        )
    }

    pub fn assistant_tool_calls(
        calls: impl IntoIterator<Item = (Option<String>, String, Value)>,
    ) -> Self {
        Self::new(
            "assistant",
            calls
                .into_iter()
                .map(|(call_id, tool_name, input)| AgentMessagePart::ToolCall {
                    call_id,
                    tool_name,
                    input,
                    input_error: None,
                })
                .collect(),
        )
    }

    pub fn context_block(kind: impl Into<String>, text: impl Into<String>) -> Self {
        Self::new(
            "user",
            vec![AgentMessagePart::Context {
                kind: kind.into(),
                text: text.into(),
                metadata: None,
            }],
        )
    }

    pub fn text_content(&self) -> String {
        self.parts
            .iter()
            .filter_map(AgentMessagePart::render_text)
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn plain_text_content(&self) -> String {
        self.parts
            .iter()
            .filter_map(AgentMessagePart::render_plain_text)
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn output_text_content(&self) -> String {
        let text = self
            .parts
            .iter()
            .filter_map(AgentMessagePart::render_output_text)
            .collect::<Vec<_>>()
            .join("\n\n");
        if text.is_empty() {
            self.plain_text_content()
        } else {
            text
        }
    }

    pub fn first_tool_call_id(&self) -> Option<&str> {
        self.parts.iter().find_map(|part| match part {
            AgentMessagePart::ToolCall { call_id, .. }
            | AgentMessagePart::ToolResult { call_id, .. } => call_id.as_deref(),
            _ => None,
        })
    }

    pub fn first_tool_output(&self) -> Option<&str> {
        self.parts.iter().find_map(|part| match part {
            AgentMessagePart::ToolResult { output, .. } => Some(output.as_str()),
            _ => None,
        })
    }

    pub fn has_image_parts(&self) -> bool {
        self.parts
            .iter()
            .any(|part| matches!(part, AgentMessagePart::Image { .. }))
    }

    pub fn tool_media_followup(
        items: &[(Option<String>, String, String)],
        supports_image: bool,
    ) -> Option<Self> {
        if items.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        if supports_image {
            let mut valid_labels = Vec::new();
            let mut valid_images = Vec::new();
            let mut omitted_notes = Vec::new();
            for (name, mime_type, data) in items {
                let label = name
                    .as_deref()
                    .map(str::trim)
                    .filter(|value| !value.is_empty());
                match super::validate_model_image_input(mime_type, data) {
                    Ok(()) => {
                        if let Some(label) = label {
                            valid_labels.push(label.to_owned());
                        }
                        valid_images.push((mime_type.clone(), data.clone()));
                    }
                    Err(reason) => {
                        let note = match label {
                            Some(label) => format!(
                                "[Tool returned image evidence omitted ({label}): {reason}.]"
                            ),
                            None => format!("[Tool returned image evidence omitted: {reason}.]"),
                        };
                        omitted_notes.push(note);
                    }
                }
            }
            if !valid_images.is_empty() {
                let text = if valid_labels.is_empty() {
                    "[Tool returned image evidence]".to_string()
                } else {
                    format!(
                        "[Tool returned image evidence]\n{}",
                        valid_labels.join("\n")
                    )
                };
                parts.push(AgentMessagePart::Text { text });
                for (mime_type, data) in valid_images {
                    parts.push(AgentMessagePart::Image { mime_type, data });
                }
            }
            if !omitted_notes.is_empty() {
                parts.push(AgentMessagePart::Text {
                    text: omitted_notes.join("\n"),
                });
            }
        } else {
            let labels = items
                .iter()
                .filter_map(|(name, _, _)| {
                    name.as_deref()
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                })
                .collect::<Vec<_>>();
            let text = if labels.is_empty() {
                "[Tool returned image evidence, omitted because the active model does not support image input.]".to_string()
            } else {
                format!(
                    "[Tool returned image evidence, omitted because the active model does not support image input.]\n{}",
                    labels.join("\n")
                )
            };
            parts.push(AgentMessagePart::Text { text });
        }
        (!parts.is_empty()).then(|| Self::new("user", parts))
    }

    /// Replaces any invalid or undersized image parts with descriptive text notices
    /// so historical/malformed media never permanently blocks model requests.
    pub fn sanitize_invalid_images(&mut self) {
        for part in &mut self.parts {
            if let AgentMessagePart::Image { mime_type, data } = part
                && let Err(reason) = super::validate_model_image_input(mime_type, data)
            {
                *part = AgentMessagePart::Text {
                    text: format!("[Image input omitted: {reason}.]"),
                };
            }
        }
    }

    /// Strips all image parts from this message after an upstream provider rejected
    /// media input, preserving a text notice for model continuity.
    pub fn strip_images_with_notice(&mut self, notice: &str) -> bool {
        let mut stripped = false;
        for part in &mut self.parts {
            if matches!(part, AgentMessagePart::Image { .. }) {
                stripped = true;
                *part = AgentMessagePart::Text {
                    text: notice.to_string(),
                };
            }
        }
        stripped
    }

    fn text(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self::new(
            role,
            vec![AgentMessagePart::Text {
                text: content.into(),
            }],
        )
    }
}

impl AgentMessagePart {
    pub fn render_plain_text(&self) -> Option<String> {
        match self {
            Self::Text { text } | Self::ReasoningSummary { text } | Self::Context { text, .. } => {
                Some(text.clone())
            }
            Self::Reasoning { .. }
            | Self::ToolCall { .. }
            | Self::ToolResult { .. }
            | Self::Image { .. } => None,
            Self::CompactionCheckpoint {
                summary, recent, ..
            } => Some(render_compaction_checkpoint(summary, recent)),
        }
    }

    pub fn render_output_text(&self) -> Option<String> {
        match self {
            Self::Text { text } => Some(text.clone()),
            Self::Image { .. } => None,
            _ => None,
        }
    }

    pub fn render_text(&self) -> Option<String> {
        match self {
            Self::Text { text } | Self::ReasoningSummary { text } | Self::Context { text, .. } => {
                Some(text.clone())
            }
            Self::Reasoning { .. } | Self::Image { .. } => None,
            Self::ToolCall {
                tool_name, input, ..
            } => Some(format!("tool_call:{tool_name}\nargs:\n{input}")),
            Self::ToolResult {
                tool_name,
                output,
                externalized,
                metadata,
                ..
            } => {
                if *externalized {
                    Some(format!(
                        "tool:{tool_name}\nresult externalized:\n{}",
                        metadata
                            .as_ref()
                            .map(Value::to_string)
                            .unwrap_or_else(|| "{}".into())
                    ))
                } else {
                    Some(format!("tool:{tool_name}\nresult:\n{output}"))
                }
            }
            Self::CompactionCheckpoint {
                summary, recent, ..
            } => Some(render_compaction_checkpoint(summary, recent)),
        }
    }
}

fn render_compaction_checkpoint(summary: &str, recent: &str) -> String {
    if recent.trim().is_empty() {
        return format!("Conversation checkpoint:\n{summary}");
    }
    format!("Conversation checkpoint:\n{summary}\n\nRecent retained context:\n{recent}")
}

fn tool_name_from_observation_text(content: &str) -> String {
    content
        .strip_prefix("tool:")
        .and_then(|rest| rest.lines().next())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("unknown")
        .to_string()
}
