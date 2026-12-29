use serde_json::{Value, json};

use crate::domain::{
    agent::{AgentMessage, AgentMessagePart},
    chat::ChatMessageAttachment,
};

pub(crate) fn user_prompt_message(
    prompt: String,
    attachments: &[ChatMessageAttachment],
) -> AgentMessage {
    if attachments.is_empty() {
        return AgentMessage::user(prompt);
    }
    let mut parts = vec![AgentMessagePart::Text { text: prompt }];
    for attachment in attachments {
        parts.push(AgentMessagePart::Context {
            kind: attachment_context_kind(attachment).into(),
            text: attachment_context_text(attachment),
            metadata: Some(attachment_context_metadata(attachment)),
        });
        if let Some((mime_type, data)) = image_part_from_attachment(attachment) {
            match crate::domain::agent::validate_model_image_input(&mime_type, &data) {
                Ok(()) => parts.push(AgentMessagePart::Image { mime_type, data }),
                Err(reason) => parts.push(AgentMessagePart::Text {
                    text: format!("[Attached image omitted: {reason}.]"),
                }),
            }
        } else if let Some((mime_type, code)) = resource_image_ref_from_attachment(attachment) {
            let uri = format!(
                "local-media:fileref:{}",
                json!({ "kind": "session_attachment", "attachmentCode": code })
            );
            parts.push(AgentMessagePart::Image {
                mime_type,
                data: uri,
            });
        }
    }
    AgentMessage::new("user", parts)
}

fn attachment_context_kind(attachment: &ChatMessageAttachment) -> &'static str {
    if attachment.kind == "inspection" {
        "page_comment"
    } else {
        "chat_attachment"
    }
}

fn attachment_context_text(attachment: &ChatMessageAttachment) -> String {
    let metadata = attachment_context_metadata(attachment);
    let tag = if attachment.kind == "inspection" {
        "page-comment"
    } else {
        "chat-attachment"
    };
    let file_details = attachment
        .file_name
        .as_deref()
        .map(|file_name| {
            let content_type = attachment
                .content_type
                .as_deref()
                .unwrap_or("application/octet-stream");
            let byte_size = attachment.byte_size.unwrap_or_default();
            format!("\nFile: {file_name} ({content_type}, {byte_size} bytes)")
        })
        .unwrap_or_default();
    let extracted_text = attachment
        .metadata
        .get("__chatAttachmentText")
        .and_then(Value::as_str)
        .map(|text| format!("\nExtracted text:\n{text}"))
        .unwrap_or_default();
    let attachment_guidance = attachment
        .resource_code
        .as_deref()
        .map(|attachment_code| {
            let file_name = attachment.file_name.as_deref().unwrap_or_default();
            let extension = std::path::Path::new(file_name)
                .extension()
                .and_then(|value| value.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let content_type = attachment
                .content_type
                .as_deref()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let is_image = content_type.starts_with("image/")
                || matches!(
                    extension.as_str(),
                    "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif"
                );
            if is_image {
                return format!(
                    "\nThis is a session image attachment, not a workspace path. Do not search the host filesystem for it. Read it with file_read using fileRef={{\"kind\":\"session_attachment\",\"attachmentCode\":\"{attachment_code}\"}} (auto-decodes images; pass mode=\"raw\" to page raw bytes). To save or copy this image into the project workspace, call chat_attachment_save with attachmentCode=\"{attachment_code}\" (or fileRef={{\"kind\":\"session_attachment\",\"attachmentCode\":\"{attachment_code}\"}}) and outputPath."
                );
            }
            match extension.as_str() {
                "docx" => format!(
                    "\nThis is a session attachment, not a workspace path. Read it with file_read using fileRef={{\"kind\":\"session_attachment\",\"attachmentCode\":\"{attachment_code}\"}} (optional document={{startParagraph, limit}}), or save the original file into the workspace with chat_attachment_save; do not pass the attachment code as path."
                ),
                "xlsx" => format!(
                    "\nThis is a session attachment, not a workspace path. Read it with file_read using fileRef={{\"kind\":\"session_attachment\",\"attachmentCode\":\"{attachment_code}\"}} (optional spreadsheet={{sheet, startRow, startColumn, rows, columns}}), or save the original file into the workspace with chat_attachment_save; do not pass the attachment code as path."
                ),
                "json" => format!(
                    "\nThis is a session attachment, not a workspace path. Read it with file_read using fileRef={{\"kind\":\"session_attachment\",\"attachmentCode\":\"{attachment_code}\"}} (pass jsonPath for RFC 6901 JSON Pointer extraction), or save it into the workspace with chat_attachment_save."
                ),
                _ => format!(
                    "\nThis is a session attachment, not a workspace path. Read it with file_read using fileRef={{\"kind\":\"session_attachment\",\"attachmentCode\":\"{attachment_code}\"}} (auto-detects text/PDF/image/docx/xlsx; supports startLine/endLine, offset/maxBytes paging, jsonPath, and mode=\"raw\" base64 fallback). To save or copy any file (including binary files) into the workspace, use chat_attachment_save with attachmentCode=\"{attachment_code}\" and outputPath. Do not pass the attachment code as path."
                ),
            }
        })
        .unwrap_or_default();
    format!(
        "<{tag} id=\"{}\" kind=\"{}\">\nSummary: {}{file_details}{extracted_text}{attachment_guidance}\nMetadata: {}\n</{tag}>",
        attachment.id, attachment.kind, attachment.summary, metadata,
    )
}

fn attachment_context_metadata(attachment: &ChatMessageAttachment) -> Value {
    let mut metadata = redacted_attachment_metadata(&attachment.metadata);
    if let Some(object) = metadata.as_object_mut() {
        object.remove("__chatAttachmentText");
    }
    metadata
}

fn redacted_attachment_metadata(metadata: &Value) -> Value {
    let mut value = metadata.clone();
    redact_attachment_metadata_value(&mut value);
    value
}

fn redact_attachment_metadata_value(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for (key, value) in object.iter_mut() {
                if key == "dataUrl"
                    && value
                        .as_str()
                        .is_some_and(|text| text.starts_with("data:image/"))
                {
                    *value = json!("[image omitted; sent as image part]");
                } else {
                    redact_attachment_metadata_value(value);
                }
            }
        }
        Value::Array(items) => {
            items.iter_mut().for_each(redact_attachment_metadata_value);
        }
        _ => {}
    }
}

fn image_part_from_attachment(attachment: &ChatMessageAttachment) -> Option<(String, String)> {
    let data_url = attachment.image_url.as_deref().or_else(|| {
        attachment
            .metadata
            .get("dom")
            .and_then(|dom| dom.get("annotationImage"))
            .and_then(|image| image.get("dataUrl"))
            .and_then(Value::as_str)
    })?;
    let (header, data) = data_url.split_once(',')?;
    let mime_type = header
        .strip_prefix("data:")
        .and_then(|value| value.strip_suffix(";base64"))?;
    if !matches!(
        mime_type,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    ) {
        return None;
    }
    let data = data.trim();
    if data.is_empty() {
        return None;
    }
    Some((mime_type.to_string(), data.to_string()))
}

fn resource_image_ref_from_attachment(attachment: &ChatMessageAttachment) -> Option<(String, String)> {
    let code = attachment.resource_code.as_deref()?.trim();
    if code.is_empty() {
        return None;
    }
    let content_type = attachment
        .content_type
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mime = match content_type.as_str() {
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" => content_type,
        "image/jpg" => "image/jpeg".to_string(),
        _ => {
            let ext = attachment
                .file_name
                .as_deref()
                .and_then(|name| std::path::Path::new(name).extension())
                .and_then(|ext| ext.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            match ext.as_str() {
                "png" => "image/png".to_string(),
                "jpg" | "jpeg" => "image/jpeg".to_string(),
                "webp" => "image/webp".to_string(),
                "gif" => "image/gif".to_string(),
                _ => return None,
            }
        }
    };
    Some((mime, code.to_string()))
}
