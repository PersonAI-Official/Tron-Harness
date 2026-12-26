use std::sync::Arc;

use serde::Deserialize;

use crate::{
    application::{
        project::{ProjectService, SaveProjectCommand},
        topic::{AddTopicReference, TopicService},
    },
    domain::{
        agent::{AgentRunContext, Tool, ToolError, ToolExecutionResult, ToolRequest},
        topic::TopicReferenceKind,
    },
};

use super::common::{
    ensure_workspace_match, enum_tool_error, json_observation, normalize_optional_token,
    optional_trimmed, parse_tool_input, resolve_optional_workspace_code,
};

pub(super) fn tools(projects: ProjectService, topics: TopicService) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(TopicCreateTool {
            projects: projects.clone(),
            topics: topics.clone(),
        }),
        Arc::new(TopicSaveNotesTool {
            projects: projects.clone(),
            topics: topics.clone(),
        }),
        Arc::new(TopicAddReferenceTool {
            projects: projects.clone(),
            topics: topics.clone(),
        }),
        Arc::new(TopicRemoveReferenceTool { projects, topics }),
    ]
}

fn actor_code(context: &AgentRunContext) -> Result<String, ToolError> {
    context
        .user_code
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .ok_or_else(|| ToolError::ExecutionFailed("Authenticated user context is required.".into()))
}

fn debug_tool_error(error: impl std::fmt::Debug) -> ToolError {
    ToolError::ExecutionFailed(format!("{error:?}"))
}

fn verify_topic_workspace(
    projects: &ProjectService,
    workspace_code: &str,
    project_code: &str,
) -> Result<(), ToolError> {
    let project = projects
        .get(project_code.trim())
        .map_err(debug_tool_error)?;
    ensure_workspace_match(workspace_code, &project.workspace_code, "topic")
}

fn parse_reference_kind(value: &str) -> Result<TopicReferenceKind, ToolError> {
    let token = normalize_optional_token(Some(value)).unwrap_or_default();
    match token.as_str() {
        "directory" => Ok(TopicReferenceKind::Directory),
        "repository" => Ok(TopicReferenceKind::Repository),
        "resource" => Ok(TopicReferenceKind::Resource),
        other => Err(enum_tool_error("kind", other)),
    }
}

#[derive(Clone)]
struct TopicCreateTool {
    projects: ProjectService,
    topics: TopicService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopicCreateInput {
    workspace_code: Option<String>,
    name: String,
    notes: Option<String>,
}

impl Tool for TopicCreateTool {
    fn name(&self) -> &str {
        "topic_create"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: TopicCreateInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let actor = actor_code(context)?;
        let project = self
            .projects
            .save(SaveProjectCommand {
                project_code: None,
                workspace_code,
                name: input.name,
            })
            .map_err(debug_tool_error)?;
        let memo = if let Some(notes) = optional_trimmed(input.notes) {
            let current = self
                .topics
                .get(&actor, &project.project_code)
                .map_err(debug_tool_error)?;
            self.topics
                .save_notes(&actor, &project.project_code, current.revision, &notes)
                .map_err(debug_tool_error)?
        } else {
            self.topics
                .get(&actor, &project.project_code)
                .map_err(debug_tool_error)?
        };
        json_observation(
            self.name(),
            &serde_json::json!({
                "project": project,
                "topic": memo,
            }),
        )
    }
}

#[derive(Clone)]
struct TopicSaveNotesTool {
    projects: ProjectService,
    topics: TopicService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopicSaveNotesInput {
    workspace_code: Option<String>,
    project_code: String,
    revision: u64,
    notes: String,
}

impl Tool for TopicSaveNotesTool {
    fn name(&self) -> &str {
        "topic_save_notes"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: TopicSaveNotesInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let actor = actor_code(context)?;
        let project_code = input.project_code.trim();
        verify_topic_workspace(&self.projects, &workspace_code, project_code)?;
        let memo = self
            .topics
            .save_notes(&actor, project_code, input.revision, &input.notes)
            .map_err(debug_tool_error)?;
        json_observation(self.name(), &memo)
    }
}

#[derive(Clone)]
struct TopicAddReferenceTool {
    projects: ProjectService,
    topics: TopicService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopicAddReferenceInput {
    workspace_code: Option<String>,
    project_code: String,
    revision: u64,
    kind: String,
    target_code: String,
    label: String,
    connection_code: Option<String>,
    url: Option<String>,
}

impl Tool for TopicAddReferenceTool {
    fn name(&self) -> &str {
        "topic_add_reference"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: TopicAddReferenceInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let actor = actor_code(context)?;
        let project_code = input.project_code.trim();
        verify_topic_workspace(&self.projects, &workspace_code, project_code)?;
        let kind = parse_reference_kind(&input.kind)?;
        let memo = self
            .topics
            .add_reference(
                &actor,
                project_code,
                input.revision,
                AddTopicReference {
                    kind,
                    connection_code: optional_trimmed(input.connection_code),
                    target_code: input.target_code,
                    label: input.label,
                    url: optional_trimmed(input.url),
                },
            )
            .map_err(debug_tool_error)?;
        json_observation(self.name(), &memo)
    }
}

#[derive(Clone)]
struct TopicRemoveReferenceTool {
    projects: ProjectService,
    topics: TopicService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopicRemoveReferenceInput {
    workspace_code: Option<String>,
    project_code: String,
    revision: u64,
    reference_code: String,
}

impl Tool for TopicRemoveReferenceTool {
    fn name(&self) -> &str {
        "topic_remove_reference"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: TopicRemoveReferenceInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let actor = actor_code(context)?;
        let project_code = input.project_code.trim();
        verify_topic_workspace(&self.projects, &workspace_code, project_code)?;
        let memo = self
            .topics
            .remove_reference(
                &actor,
                project_code,
                input.revision,
                input.reference_code.trim(),
            )
            .map_err(debug_tool_error)?;
        json_observation(self.name(), &memo)
    }
}
