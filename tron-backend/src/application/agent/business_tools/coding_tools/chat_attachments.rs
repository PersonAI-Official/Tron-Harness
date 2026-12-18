use std::{
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    application::resource::ResourceService,
    domain::agent::{AgentRunContext, Tool, ToolError, ToolExecutionResult, ToolRequest},
};

use super::{json_observation, parse_tool_input, resolve_path};
use tron_i18n::t;

const DEFAULT_READ_BYTES: usize = 64 * 1024;
const MAX_READ_BYTES: usize = 256 * 1024;
const DEFAULT_JSON_VALUE_BYTES: usize = 64 * 1024;
const MAX_JSON_VALUE_BYTES: usize = 256 * 1024;
const MAX_JSON_OBJECT_KEYS: usize = 100;

pub(super) fn tools(resources: ResourceService) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(ChatAttachmentListTool {
            resources: resources.clone(),
        }),
        Arc::new(ChatAttachmentReadTextTool {
            resources: resources.clone(),
        }),
        Arc::new(ChatAttachmentParseJsonTool {
            resources: resources.clone(),
        }),
        Arc::new(ChatAttachmentSaveTool { resources }),
    ]
}

#[derive(Clone)]
struct ChatAttachmentReadTextTool {
    resources: ResourceService,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChatAttachmentReadTextInput {
    attachment_code: Option<String>,
    file_ref: Option<Value>,
    start_byte: Option<u64>,
    offset: Option<u64>,
    max_bytes: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatAttachmentDescriptor {
    attachment_code: String,
    file_name: String,
    content_type: String,
    byte_size: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatAttachmentTextOutput {
    // Unified `session_file_read`-compatible page fields.
    file_ref: Value,
    size_bytes: u64,
    offset: u64,
    returned_bytes: usize,
    next_offset: u64,
    eof: bool,
    encoding: &'static str,
    content: String,
    // Legacy `chat_attachment_read_text` fields for historical callers.
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment: Option<ChatAttachmentDescriptor>,
    start_byte: u64,
    end_byte: u64,
    next_start_byte: Option<u64>,
    end_of_file: bool,
    truncated: bool,
}

impl Tool for ChatAttachmentReadTextTool {
    fn name(&self) -> &str {
        "chat_attachment_read_text"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let locale = context.locale.as_str();
        let input: ChatAttachmentReadTextInput = parse_tool_input(request.input, locale)?;
        let max_bytes = bounded_limit(locale, input.max_bytes, DEFAULT_READ_BYTES, MAX_READ_BYTES)?;
        let requested_offset = input.offset.or(input.start_byte).unwrap_or(0);
        conversation_code(context)?;
        let file_ref =
            normalize_session_file_reference(locale, input.file_ref, input.attachment_code)?;
        let page = read_unified_file_page(
            locale,
            context,
            &self.resources,
            &file_ref,
            requested_offset,
            max_bytes,
        )?;
        let decoded = decode_file_page(&page.bytes);
        let next_offset = page.offset.saturating_add(decoded.returned_bytes as u64);
        let eof = next_offset >= page.size_bytes;
        json_observation(
            self.name(),
            &ChatAttachmentTextOutput {
                file_ref: page.file_ref,
                size_bytes: page.size_bytes,
                offset: page.offset,
                returned_bytes: decoded.returned_bytes,
                next_offset,
                eof,
                encoding: decoded.encoding,
                content: decoded.content,
                attachment: page.attachment.as_ref().map(descriptor),
                start_byte: page.offset,
                end_byte: next_offset,
                next_start_byte: (!eof).then_some(next_offset),
                end_of_file: eof,
                truncated: !eof,
            },
        )
    }
}

struct UnifiedFilePage {
    file_ref: Value,
    size_bytes: u64,
    offset: u64,
    bytes: Vec<u8>,
    attachment: Option<crate::domain::resource::ChatSessionAttachmentRecord>,
}

struct DecodedFilePage {
    content: String,
    encoding: &'static str,
    returned_bytes: usize,
}

/// Normalize the legacy `attachmentCode` input and the unified `fileRef` input
/// into one session file reference. Workspace paths are not session files.
fn normalize_session_file_reference(
    locale: &str,
    file_ref: Option<Value>,
    attachment_code: Option<String>,
) -> Result<Value, ToolError> {
    match (file_ref, attachment_code) {
        (Some(_), Some(_)) => Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.ambiguous_source",
                locale = locale
            )
            .into_owned(),
        )),
        (None, None) => Err(ToolError::ExecutionFailed(
            t!("agent_runtime.tool.attachment.required", locale = locale).into_owned(),
        )),
        (None, Some(code)) => {
            let code = code.trim();
            if code.is_empty() {
                return Err(ToolError::ExecutionFailed(
                    t!(
                        "agent_runtime.tool.file_ref.attachment_code_required",
                        locale = locale
                    )
                    .into_owned(),
                ));
            }
            Ok(serde_json::json!({
                "kind": "session_attachment",
                "attachmentCode": code,
            }))
        }
        (Some(value), None) => {
            let reference: super::super::file_access::AgentFileRef =
                serde_json::from_value(value).map_err(|error| {
                    ToolError::ExecutionFailed(t!(
                        "agent_runtime.tool.file_ref.invalid_reference",
                        locale = locale,
                        detail = error
                    ))
                })?;
            match reference {
                super::super::file_access::AgentFileRef::SessionAttachment { attachment_code } => {
                    let code = attachment_code.trim();
                    if code.is_empty() {
                        return Err(ToolError::ExecutionFailed(
                            t!(
                                "agent_runtime.tool.file_ref.attachment_code_required",
                                locale = locale
                            )
                            .into_owned(),
                        ));
                    }
                    Ok(serde_json::json!({
                        "kind": "session_attachment",
                        "attachmentCode": code,
                    }))
                }
                super::super::file_access::AgentFileRef::OffloadedOutput { id } => {
                    let id = id.trim();
                    if id.is_empty() {
                        return Err(ToolError::ExecutionFailed(
                            t!(
                                "agent_runtime.tool.file_ref.offloaded_output_id_required",
                                locale = locale
                            )
                            .into_owned(),
                        ));
                    }
                    Ok(serde_json::json!({"kind": "offloaded_output", "id": id}))
                }
                super::super::file_access::AgentFileRef::WorkspacePath { .. } => {
                    Err(ToolError::ExecutionFailed(
                        t!(
                            "agent_runtime.tool.file_ref.session_or_offloaded_only",
                            locale = locale
                        )
                        .into_owned(),
                    ))
                }
            }
        }
    }
}

fn read_unified_file_page(
    locale: &str,
    context: &AgentRunContext,
    resources: &ResourceService,
    file_ref: &Value,
    requested_offset: u64,
    max_bytes: usize,
) -> Result<UnifiedFilePage, ToolError> {
    match file_ref.get("kind").and_then(Value::as_str) {
        Some("session_attachment") => {
            let attachment_code = file_ref
                .get("attachmentCode")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let (record, start, bytes) = super::super::file_access::read_session_attachment_range(
                resources,
                context,
                attachment_code,
                requested_offset,
                max_bytes as u64,
            )
            .map_err(|error| {
                ToolError::ExecutionFailed(t!(
                    "agent_runtime.tool.attachment.read_failed",
                    locale = locale,
                    attachment_code = attachment_code,
                    detail = error
                ))
            })?;
            Ok(UnifiedFilePage {
                file_ref: serde_json::json!({
                    "kind": "session_attachment",
                    "attachmentCode": record.attachment_code,
                }),
                size_bytes: record.byte_size,
                offset: start,
                bytes,
                attachment: Some(record),
            })
        }
        Some("offloaded_output") => {
            let id = file_ref.get("id").and_then(Value::as_str).unwrap_or_default();
            let range = super::super::file_access::read_offloaded_output_range(
                context,
                id,
                requested_offset,
                max_bytes,
            )?;
            Ok(UnifiedFilePage {
                file_ref: serde_json::json!({"kind": "offloaded_output", "id": id.trim()}),
                size_bytes: range.size_bytes,
                offset: range.offset,
                bytes: range.bytes,
                attachment: None,
            })
        }
        _ => Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.file_ref.session_or_offloaded_only",
                locale = locale
            )
            .into_owned(),
        )),
    }
}

/// Match the framework `session_file_read` decoding: valid UTF-8 is text (a
/// split trailing codepoint is left for the next page), other bytes are base64.
fn decode_file_page(bytes: &[u8]) -> DecodedFilePage {
    match std::str::from_utf8(bytes) {
        Ok(text) => DecodedFilePage {
            content: text.to_owned(),
            encoding: "utf8",
            returned_bytes: bytes.len(),
        },
        Err(error) if error.error_len().is_none() && error.valid_up_to() > 0 => {
            let returned_bytes = error.valid_up_to();
            DecodedFilePage {
                content: String::from_utf8_lossy(&bytes[..returned_bytes]).into_owned(),
                encoding: "utf8",
                returned_bytes,
            }
        }
        Err(_) => DecodedFilePage {
            content: base64::engine::general_purpose::STANDARD.encode(bytes),
            encoding: "base64",
            returned_bytes: bytes.len(),
        },
    }
}

#[derive(Clone)]
struct ChatAttachmentParseJsonTool {
    resources: ResourceService,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChatAttachmentParseJsonInput {
    attachment_code: Option<String>,
    file_ref: Option<Value>,
    json_path: Option<String>,
    max_value_bytes: Option<usize>,
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonDocumentStats {
    nodes: usize,
    objects: usize,
    arrays: usize,
    strings: usize,
    numbers: usize,
    booleans: usize,
    nulls: usize,
    object_keys: usize,
    max_depth: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct JsonSelection {
    path: String,
    value_type: &'static str,
    array_length: Option<usize>,
    string_length: Option<usize>,
    object_keys: Vec<String>,
    object_keys_truncated: bool,
    serialized_bytes: usize,
    value: Option<Value>,
    value_truncated: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatAttachmentJsonOutput {
    attachment: Option<ChatAttachmentDescriptor>,
    file_name: String,
    file_ref: Value,
    valid_json: bool,
    root_type: &'static str,
    document: JsonDocumentStats,
    selection: JsonSelection,
}

impl Tool for ChatAttachmentParseJsonTool {
    fn name(&self) -> &str {
        "chat_attachment_parse_json"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let locale = context.locale.as_str();
        let input: ChatAttachmentParseJsonInput = parse_tool_input(request.input, locale)?;
        let max_value_bytes = bounded_limit(
            locale,
            input.max_value_bytes,
            DEFAULT_JSON_VALUE_BYTES,
            MAX_JSON_VALUE_BYTES,
        )?;
        let source_input = match (input.file_ref, input.attachment_code) {
            (Some(file_ref), None) => serde_json::json!({"fileRef": file_ref}),
            (None, Some(attachment_code)) => serde_json::json!({
                "fileRef": {
                    "kind": "session_attachment",
                    "attachmentCode": attachment_code
                }
            }),
            (Some(_), Some(_)) => {
                return Err(ToolError::ExecutionFailed(
                    t!(
                        "agent_runtime.tool.attachment.ambiguous_source",
                        locale = locale
                    )
                    .into_owned(),
                ));
            }
            (None, None) => {
                return Err(ToolError::ExecutionFailed(
                    t!("agent_runtime.tool.attachment.required", locale = locale).into_owned(),
                ));
            }
        };
        let source = super::super::file_access::resolve_input_file(
            &source_input,
            context,
            &self.resources.for_agent_in_workspace(
                context.agent_code.as_deref(),
                context.execution_workspace_code(),
            ),
        )?;
        let record = source.attachment_record.as_ref();
        let document = serde_json::from_slice::<Value>(&source.bytes).map_err(|error| {
            ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.invalid_json",
                locale = locale,
                file_name = source.file_name,
                detail = error
            ))
        })?;
        let mut stats = JsonDocumentStats::default();
        collect_json_stats(&document, 0, &mut stats);
        let path = input.json_path.unwrap_or_default();
        if !path.is_empty() && !path.starts_with('/') {
            return Err(ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.attachment.invalid_json_pointer",
                    locale = locale
                )
                .into_owned(),
            ));
        }
        let selected = document.pointer(&path).ok_or_else(|| {
            ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.json_pointer_missing",
                locale = locale,
                path = path
            ))
        })?;
        let selection = select_json_value(locale, &path, selected, max_value_bytes)?;
        json_observation(
            self.name(),
            &ChatAttachmentJsonOutput {
                attachment: record.map(descriptor),
                file_name: source.file_name,
                file_ref: source.reference,
                valid_json: true,
                root_type: json_type(&document),
                document: stats,
                selection,
            },
        )
    }
}

#[derive(Clone)]
struct ChatAttachmentListTool {
    resources: ResourceService,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChatAttachmentListInput {}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatAttachmentListItem {
    attachment_code: String,
    file_name: String,
    content_type: String,
    byte_size: u64,
    created_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatAttachmentListOutput {
    attachments: Vec<ChatAttachmentListItem>,
    total: usize,
}

impl Tool for ChatAttachmentListTool {
    fn name(&self) -> &str {
        "chat_attachment_list"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let locale = context.locale.as_str();
        let _: ChatAttachmentListInput = parse_tool_input(request.input, locale)?;
        conversation_code(context)?;
        let records = super::super::file_access::list_session_attachments(&self.resources, context)
            .map_err(|error| {
                ToolError::ExecutionFailed(t!(
                    "agent_runtime.tool.attachment.list_failed",
                    locale = locale,
                    detail = error
                ))
            })?;
        let attachments = records
            .into_iter()
            .map(|record| ChatAttachmentListItem {
                attachment_code: record.attachment_code,
                file_name: record.file_name,
                content_type: record.content_type,
                byte_size: record.byte_size,
                created_at: record.created_at,
            })
            .collect::<Vec<_>>();
        let total = attachments.len();
        json_observation(
            self.name(),
            &ChatAttachmentListOutput { attachments, total },
        )
    }
}

#[derive(Clone)]
struct ChatAttachmentSaveTool {
    resources: ResourceService,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChatAttachmentSaveInput {
    file_ref: Option<Value>,
    attachment_code: Option<String>,
    output_path: String,
    overwrite: Option<bool>,
    create_parents: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatAttachmentSaveOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    attachment: Option<ChatAttachmentDescriptor>,
    file_ref: Value,
    path: PathBuf,
    bytes_written: u64,
    overwritten: bool,
    created_parents: bool,
    sha256: String,
}

enum SaveSource {
    SessionAttachment {
        attachment_code: String,
    },
    OffloadedOutput {
        id: String,
        file_name: String,
        bytes: Vec<u8>,
    },
}

impl SaveSource {
    fn label(&self) -> &str {
        match self {
            Self::SessionAttachment { attachment_code } => attachment_code,
            Self::OffloadedOutput { id, .. } => id,
        }
    }

    fn file_name(&self) -> Option<&str> {
        match self {
            Self::SessionAttachment { .. } => None,
            Self::OffloadedOutput { file_name, .. } => Some(file_name),
        }
    }
}

fn parse_save_source(
    locale: &str,
    context: &AgentRunContext,
    file_ref: Option<Value>,
    attachment_code: Option<String>,
) -> Result<SaveSource, ToolError> {
    let reference = normalize_session_file_reference(locale, file_ref, attachment_code)?;
    match reference.get("kind").and_then(Value::as_str) {
        Some("session_attachment") => Ok(SaveSource::SessionAttachment {
            attachment_code: reference
                .get("attachmentCode")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        Some("offloaded_output") => {
            let id = reference
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let artifact = super::super::file_access::read_offloaded_output(context, &id)?;
            Ok(SaveSource::OffloadedOutput {
                id,
                file_name: artifact.file_name,
                bytes: artifact.bytes,
            })
        }
        _ => Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.file_ref.session_or_offloaded_only",
                locale = locale
            )
            .into_owned(),
        )),
    }
}

impl Tool for ChatAttachmentSaveTool {
    fn name(&self) -> &str {
        "chat_attachment_save"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let locale = context.locale.as_str();
        let input: ChatAttachmentSaveInput = parse_tool_input(request.input, locale)?;
        conversation_code(context)?;
        let source = parse_save_source(locale, context, input.file_ref, input.attachment_code)?;
        let source_label = source.label();
        let overwrite = input.overwrite.unwrap_or(false);
        let create_parents = input.create_parents.unwrap_or(true);
        let scoped_resources = self.resources.for_agent_in_workspace(
            context.agent_code.as_deref(),
            context.execution_workspace_code(),
        );
        let (target_path, created_parents, existed) = prepare_save_target(
            locale,
            context,
            &scoped_resources,
            source_label,
            source.file_name(),
            &input.output_path,
            overwrite,
            create_parents,
        )?;
        let parent = target_path.parent().ok_or_else(|| {
            ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.attachment.output_parent_missing",
                    locale = locale
                )
                .into_owned(),
            )
        })?;
        let canonical_parent = crate::shared::path::canonicalize(parent).map_err(|error| {
            ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.save_failed",
                locale = locale,
                attachment_code = source_label,
                detail = error
            ))
        })?;
        let final_path = match target_path.file_name() {
            Some(file_name) => canonical_parent.join(file_name),
            None => {
                return Err(ToolError::ExecutionFailed(
                    t!(
                        "agent_runtime.tool.attachment.output_is_directory",
                        locale = locale
                    )
                    .into_owned(),
                ));
            }
        };
        if super::super::file_access::is_inside_storage_roots(&scoped_resources, &final_path) {
            return Err(ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.attachment.output_in_storage_root",
                    locale = locale
                )
                .into_owned(),
            ));
        }

        let temp = tempfile::NamedTempFile::new_in(&canonical_parent).map_err(|error| {
            ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.save_failed",
                locale = locale,
                attachment_code = source_label,
                detail = error
            ))
        })?;
        let mut writer = Sha256Writer::new(temp);
        let (attachment, file_ref) = match &source {
            SaveSource::SessionAttachment { attachment_code } => {
                let record = super::super::file_access::copy_session_attachment_to_writer(
                    &self.resources,
                    context,
                    attachment_code,
                    &mut writer,
                )
                .map_err(|error| {
                    ToolError::ExecutionFailed(t!(
                        "agent_runtime.tool.attachment.save_failed",
                        locale = locale,
                        attachment_code = source_label,
                        detail = error
                    ))
                })?;
                (
                    Some(descriptor(&record)),
                    serde_json::json!({
                        "kind": "session_attachment",
                        "attachmentCode": record.attachment_code,
                    }),
                )
            }
            SaveSource::OffloadedOutput { id, bytes, .. } => {
                writer.write_all(bytes).map_err(|error| {
                    ToolError::ExecutionFailed(t!(
                        "agent_runtime.tool.attachment.save_failed",
                        locale = locale,
                        attachment_code = source_label,
                        detail = error
                    ))
                })?;
                (
                    None,
                    serde_json::json!({"kind": "offloaded_output", "id": id}),
                )
            }
        };
        writer.flush().map_err(|error| {
            ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.save_failed",
                locale = locale,
                attachment_code = source_label,
                detail = error
            ))
        })?;
        let (temp, sha256, bytes_written) = writer.finish();
        temp.as_file().sync_all().map_err(|error| {
            ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.save_failed",
                locale = locale,
                attachment_code = source_label,
                detail = error
            ))
        })?;

        let persist_result = if overwrite {
            temp.persist(&final_path)
        } else {
            temp.persist_noclobber(&final_path)
        };
        if let Err(error) = persist_result {
            let message = if !overwrite && error.error.kind() == io::ErrorKind::AlreadyExists {
                t!(
                    "agent_runtime.tool.attachment.output_exists",
                    locale = locale,
                    path = final_path.display()
                )
            } else {
                t!(
                    "agent_runtime.tool.attachment.save_failed",
                    locale = locale,
                    attachment_code = source_label,
                    detail = error.error
                )
            };
            return Err(ToolError::ExecutionFailed(message));
        }

        json_observation(
            self.name(),
            &ChatAttachmentSaveOutput {
                attachment,
                file_ref,
                path: final_path,
                bytes_written,
                overwritten: existed && overwrite,
                created_parents,
                sha256,
            },
        )
    }
}

fn prepare_save_target(
    locale: &str,
    context: &AgentRunContext,
    resources: &ResourceService,
    source_label: &str,
    source_file_name: Option<&str>,
    raw_output_path: &str,
    overwrite: bool,
    create_parents: bool,
) -> Result<(PathBuf, bool, bool), ToolError> {
    let trimmed_output = raw_output_path.trim();
    let mut target_path = resolve_path(context, trimmed_output)?;
    let treats_as_directory =
        trimmed_output.ends_with('/') || trimmed_output.ends_with('\\') || target_path.is_dir();
    if treats_as_directory {
        let file_name = match source_file_name {
            Some(file_name) => validate_attachment_file_name(locale, file_name)?,
            None => {
                let (record, _, _) = super::super::file_access::read_session_attachment_range(
                    resources,
                    context,
                    source_label,
                    0,
                    0,
                )
                .map_err(|error| {
                    ToolError::ExecutionFailed(t!(
                        "agent_runtime.tool.attachment.read_failed",
                        locale = locale,
                        attachment_code = source_label,
                        detail = error
                    ))
                })?;
                validate_attachment_file_name(locale, &record.file_name)?
            }
        };
        let joined = target_path.join(file_name);
        target_path = resolve_path(context, &joined.to_string_lossy())?;
    }

    if super::super::file_access::is_inside_storage_roots(resources, &target_path) {
        return Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.output_in_storage_root",
                locale = locale
            )
            .into_owned(),
        ));
    }

    let parent = target_path.parent().ok_or_else(|| {
        ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.output_parent_missing",
                locale = locale
            )
            .into_owned(),
        )
    })?;
    if super::super::file_access::is_inside_storage_roots(resources, parent) {
        return Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.output_in_storage_root",
                locale = locale
            )
            .into_owned(),
        ));
    }

    let mut created_parents = false;
    if !parent.exists() {
        if !create_parents {
            return Err(ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.attachment.output_parent_missing",
                    locale = locale
                )
                .into_owned(),
            ));
        }
        fs::create_dir_all(parent).map_err(|error| {
            ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.save_failed",
                locale = locale,
                attachment_code = source_label,
                detail = error
            ))
        })?;
        created_parents = true;
    } else if !parent.is_dir() {
        return Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.output_parent_missing",
                locale = locale
            )
            .into_owned(),
        ));
    }

    // Re-validate after creating parent directories so newly created segments
    // resolve inside the authorized workspace and outside storage roots.
    let canonical_parent = crate::shared::path::canonicalize(parent).map_err(|error| {
        ToolError::ExecutionFailed(t!(
            "agent_runtime.tool.attachment.save_failed",
            locale = locale,
            attachment_code = source_label,
            detail = error
        ))
    })?;
    resolve_path(context, &canonical_parent.to_string_lossy())?;
    if super::super::file_access::is_inside_storage_roots(resources, &canonical_parent) {
        return Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.output_in_storage_root",
                locale = locale
            )
            .into_owned(),
        ));
    }

    let existed = match fs::symlink_metadata(&target_path) {
        Ok(metadata) => {
            if metadata.is_dir() {
                return Err(ToolError::ExecutionFailed(
                    t!(
                        "agent_runtime.tool.attachment.output_is_directory",
                        locale = locale
                    )
                    .into_owned(),
                ));
            }
            if !overwrite {
                return Err(ToolError::ExecutionFailed(t!(
                    "agent_runtime.tool.attachment.output_exists",
                    locale = locale,
                    path = target_path.display()
                )));
            }
            true
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => {
            return Err(ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.attachment.save_failed",
                locale = locale,
                attachment_code = source_label,
                detail = error
            )));
        }
    };

    Ok((target_path, created_parents, existed))
}

fn validate_attachment_file_name(locale: &str, raw: &str) -> Result<String, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.chars().any(char::is_control)
    {
        return Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.invalid_file_name",
                locale = locale
            )
            .into_owned(),
        ));
    }
    let mut components = Path::new(trimmed).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(trimmed.to_owned()),
        _ => Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.invalid_file_name",
                locale = locale
            )
            .into_owned(),
        )),
    }
}

struct Sha256Writer<W> {
    inner: W,
    hasher: Sha256,
    bytes_written: u64,
}

impl<W> Sha256Writer<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            hasher: Sha256::new(),
            bytes_written: 0,
        }
    }

    fn finish(self) -> (W, String, u64) {
        let digest = hex::encode(self.hasher.finalize());
        (self.inner, digest, self.bytes_written)
    }
}

impl<W: Write> Write for Sha256Writer<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.hasher.update(&buf[..written]);
        self.bytes_written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn conversation_code(context: &AgentRunContext) -> Result<&str, ToolError> {
    context
        .conversation_code
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.attachment.session_required",
                    locale = context.locale.as_str()
                )
                .into_owned(),
            )
        })
}

fn descriptor(
    record: &crate::domain::resource::ChatSessionAttachmentRecord,
) -> ChatAttachmentDescriptor {
    ChatAttachmentDescriptor {
        attachment_code: record.attachment_code.clone(),
        file_name: record.file_name.clone(),
        content_type: record.content_type.clone(),
        byte_size: record.byte_size,
    }
}

fn bounded_limit(
    locale: &str,
    requested: Option<usize>,
    default: usize,
    maximum: usize,
) -> Result<usize, ToolError> {
    let limit = requested.unwrap_or(default);
    if limit == 0 {
        return Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.attachment.limit_positive",
                locale = locale
            )
            .into_owned(),
        ));
    }
    Ok(limit.min(maximum))
}

fn collect_json_stats(value: &Value, depth: usize, stats: &mut JsonDocumentStats) {
    stats.nodes += 1;
    stats.max_depth = stats.max_depth.max(depth);
    match value {
        Value::Null => stats.nulls += 1,
        Value::Bool(_) => stats.booleans += 1,
        Value::Number(_) => stats.numbers += 1,
        Value::String(_) => stats.strings += 1,
        Value::Array(items) => {
            stats.arrays += 1;
            for item in items {
                collect_json_stats(item, depth + 1, stats);
            }
        }
        Value::Object(object) => {
            stats.objects += 1;
            stats.object_keys += object.len();
            for item in object.values() {
                collect_json_stats(item, depth + 1, stats);
            }
        }
    }
}

fn select_json_value(
    locale: &str,
    path: &str,
    value: &Value,
    max_value_bytes: usize,
) -> Result<JsonSelection, ToolError> {
    let serialized = serde_json::to_vec(value).map_err(|error| {
        ToolError::ExecutionFailed(t!(
            "agent_runtime.tool.attachment.serialize_selection_failed",
            locale = locale,
            detail = error
        ))
    })?;
    let (object_keys, object_keys_truncated) = match value {
        Value::Object(object) => {
            let keys = object
                .keys()
                .take(MAX_JSON_OBJECT_KEYS)
                .cloned()
                .collect::<Vec<_>>();
            (keys, object.len() > MAX_JSON_OBJECT_KEYS)
        }
        _ => (Vec::new(), false),
    };
    Ok(JsonSelection {
        path: path.to_string(),
        value_type: json_type(value),
        array_length: value.as_array().map(Vec::len),
        string_length: value.as_str().map(|text| text.chars().count()),
        object_keys,
        object_keys_truncated,
        serialized_bytes: serialized.len(),
        value: (serialized.len() <= max_value_bytes).then(|| value.clone()),
        value_truncated: serialized.len() > max_value_bytes,
    })
}

fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
