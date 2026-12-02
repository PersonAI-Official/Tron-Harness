use crate::{
    app::AppRagService,
    application::{
        knowledge_base::KnowledgeBaseService,
        rag::{RagIdentity, RagQueryInput},
    },
    domain::agent::{
        AgentRunContext, Tool, ToolError, ToolExecutionControl, ToolExecutionFuture,
        ToolExecutionResult, ToolObservation, ToolObservationMedia, ToolRequest,
    },
};
use serde::Deserialize;
use std::sync::Arc;
use tron_i18n::t;

pub fn rag_search_tool(rag: AppRagService, access: KnowledgeBaseService) -> Arc<dyn Tool> {
    Arc::new(RagSearchTool { rag, access })
}

pub fn rag_read_image_tool(access: KnowledgeBaseService) -> Arc<dyn Tool> {
    Arc::new(RagReadImageTool { access })
}
struct RagSearchTool {
    rag: AppRagService,
    access: KnowledgeBaseService,
}
impl Tool for RagSearchTool {
    fn exec_async<'a>(
        &'a self,
        request: ToolRequest,
        context: &'a AgentRunContext,
        control: &'a dyn ToolExecutionControl,
    ) -> Option<ToolExecutionFuture<'a>> {
        Some(Box::pin(async move {
            control.check_active()?;
            let locale = context.locale.as_str();
            let (input, identity) = search_input(request, context)?;
            let result = tokio::select! {
                _ = control.cancelled() => return Err(ToolError::ExecutionFailed(t!("agent_runtime.tool.rag.cancelled", locale = locale).into_owned())),
                result = tokio::time::timeout(control.remaining(), self.rag.search(&self.access, &identity, input, None)) =>
                    result.map_err(|_| ToolError::ExecutionFailed(t!("agent_runtime.tool.rag.timed_out", locale = locale).into_owned()))?.map_err(|error| ToolError::ExecutionFailed(error.to_string()))?,
            };
            control.check_active()?;
            observation(self.name(), &result)
        }))
    }
    fn name(&self) -> &str {
        "rag_search"
    }
    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let (input, identity) = search_input(request, context)?;
        let rag = self.rag.clone();
        let access = self.access.clone();
        let output = std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(rag.search(&access, &identity, input, None))
                .map_err(|error| error.to_string())
        })
        .join()
        .map_err(|_| {
            ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.rag.worker_failed",
                    locale = context.locale.as_str()
                )
                .into_owned(),
            )
        })?
        .map_err(ToolError::ExecutionFailed)?;
        observation(self.name(), &output)
    }
}

struct RagReadImageTool {
    access: KnowledgeBaseService,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RagReadImageInput {
    resource_code: String,
}

impl Tool for RagReadImageTool {
    fn name(&self) -> &str {
        "rag_read_image"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let locale = context.locale.as_str();
        let input: RagReadImageInput = serde_json::from_value(request.input)
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
        let identity = rag_identity(context)?;
        if !context.model.supports_image_input {
            let body = serde_json::json!({
                "supported": false,
                "resourceCode": input.resource_code,
                "images": [],
                "warnings": [t!(
                    "agent_runtime.tool.rag.image_model_unsupported",
                    locale = locale
                )],
            });
            return observation(self.name(), &body);
        }
        let visual = self
            .access
            .visual_evidence_for_resource_codes(
                &identity.user_code,
                &identity.workspace_code,
                &identity.agent_code,
                &[input.resource_code],
            )
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
        let mut warnings = visual
            .warnings
            .into_iter()
            .map(|warning| {
                crate::shared::i18n_message::render_stored(
                    &warning,
                    locale,
                    Some("rag.search.warning_unavailable"),
                )
            })
            .collect::<Vec<_>>();
        let mut images_meta = Vec::new();
        let mut media = Vec::new();
        for evidence in visual.evidence {
            match eliteforge_agent_memory::prepare_inline_image_evidence(
                &evidence.bytes,
                Some(evidence.source_reference.clone()),
                Default::default(),
            ) {
                Ok(prepared) => {
                    let data = match prepared.source {
                        eliteforge_agent_core::MediaSource::Base64(data) => data,
                        eliteforge_agent_core::MediaSource::Url(url) => url,
                    };
                    images_meta.push(serde_json::json!({
                        "resourceCode": evidence.resource_code,
                        "sourceReference": evidence.source_reference,
                        "mimeType": prepared.mime_type,
                    }));
                    media.push(ToolObservationMedia {
                        mime_type: prepared.mime_type,
                        base64_data: data,
                        label: evidence.source_reference,
                    });
                }
                Err(_) => {
                    warnings.push(t!(
                        "agent_runtime.context.knowledge.image_unsupported",
                        locale = locale,
                        resource_code = evidence.resource_code
                    ));
                }
            }
        }
        let body = serde_json::json!({
            "supported": true,
            "images": images_meta,
            "warnings": warnings,
        });
        let output = serde_json::to_string(&body)
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
        Ok(ToolExecutionResult::with_media(
            ToolObservation {
                tool_name: self.name().into(),
                output,
            },
            media,
        ))
    }
}

fn rag_identity(context: &AgentRunContext) -> Result<RagIdentity, ToolError> {
    let locale = context.locale.as_str();
    Ok(RagIdentity {
        user_code: context.user_code.clone().ok_or_else(|| {
            ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.rag.missing_user_identity",
                    locale = locale
                )
                .into_owned(),
            )
        })?,
        workspace_code: context.execution_workspace_code().to_owned(),
        agent_code: context.agent_code.clone().ok_or_else(|| {
            ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.rag.missing_agent_identity",
                    locale = locale
                )
                .into_owned(),
            )
        })?,
    })
}

fn search_input(
    request: ToolRequest,
    context: &AgentRunContext,
) -> Result<(RagQueryInput, RagIdentity), ToolError> {
    let input: RagQueryInput = serde_json::from_value(request.input)
        .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
    Ok((input, rag_identity(context)?))
}
fn observation(
    name: &str,
    output: &impl serde::Serialize,
) -> Result<ToolExecutionResult, ToolError> {
    Ok(ToolExecutionResult::observation(ToolObservation {
        tool_name: name.into(),
        output: serde_json::to_string(output)
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?,
    }))
}
