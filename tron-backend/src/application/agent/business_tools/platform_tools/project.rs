use std::sync::Arc;

use serde::Deserialize;

use crate::{
    application::project::{ProjectService, SaveProjectCommand},
    domain::agent::{AgentRunContext, Tool, ToolError, ToolExecutionResult, ToolRequest},
};

use super::common::{
    ensure_workspace_match, json_observation, optional_trimmed, page_records, parse_tool_input,
    resolve_optional_workspace_code,
};

pub(super) fn tools(projects: ProjectService) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(ProjectPageTool {
            projects: projects.clone(),
        }),
        Arc::new(ProjectGetTool {
            projects: projects.clone(),
        }),
        Arc::new(ProjectCreateTool {
            projects: projects.clone(),
        }),
        Arc::new(ProjectUpdateTool {
            projects: projects.clone(),
        }),
        Arc::new(ProjectReorderTool { projects }),
    ]
}

#[derive(Clone)]
struct ProjectPageTool {
    projects: ProjectService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectPageInput {
    workspace_code: Option<String>,
    current: Option<usize>,
    size: Option<usize>,
    search: Option<String>,
}

fn project_tool_error(error: impl std::fmt::Debug) -> ToolError {
    ToolError::ExecutionFailed(format!("{error:?}"))
}

impl Tool for ProjectPageTool {
    fn name(&self) -> &str {
        "project_page"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: ProjectPageInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let search = optional_trimmed(input.search).map(|v| v.to_ascii_lowercase());
        let mut records = self
            .projects
            .list(&workspace_code)
            .map_err(project_tool_error)?;
        if let Some(query) = search.as_deref() {
            records.retain(|project| {
                format!("{} {}", project.project_code, project.name)
                    .to_ascii_lowercase()
                    .contains(query)
            });
        }
        let output = page_records(records, input.current, input.size);
        json_observation(self.name(), &output)
    }
}

#[derive(Clone)]
struct ProjectGetTool {
    projects: ProjectService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectCodeInput {
    workspace_code: Option<String>,
    project_code: String,
}

impl Tool for ProjectGetTool {
    fn name(&self) -> &str {
        "project_get"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: ProjectCodeInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let project = self
            .projects
            .get(input.project_code.trim())
            .map_err(project_tool_error)?;
        ensure_workspace_match(&workspace_code, &project.workspace_code, "project")?;
        json_observation(self.name(), &project)
    }
}

#[derive(Clone)]
struct ProjectCreateTool {
    projects: ProjectService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectCreateInput {
    workspace_code: Option<String>,
    name: String,
}

impl Tool for ProjectCreateTool {
    fn name(&self) -> &str {
        "project_create"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: ProjectCreateInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let created = self
            .projects
            .save(SaveProjectCommand {
                project_code: None,
                workspace_code,
                name: input.name,
            })
            .map_err(project_tool_error)?;
        json_observation(self.name(), &created)
    }
}

#[derive(Clone)]
struct ProjectUpdateTool {
    projects: ProjectService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectUpdateInput {
    workspace_code: Option<String>,
    project_code: String,
    name: String,
}

impl Tool for ProjectUpdateTool {
    fn name(&self) -> &str {
        "project_update"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: ProjectUpdateInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        let updated = self
            .projects
            .save(SaveProjectCommand {
                project_code: Some(input.project_code.trim().to_string()),
                workspace_code,
                name: input.name,
            })
            .map_err(project_tool_error)?;
        json_observation(self.name(), &updated)
    }
}

#[derive(Clone)]
struct ProjectReorderTool {
    projects: ProjectService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProjectReorderInput {
    workspace_code: Option<String>,
    project_codes: Vec<String>,
}

impl Tool for ProjectReorderTool {
    fn name(&self) -> &str {
        "project_reorder"
    }

    fn exec(
        &self,
        request: ToolRequest,
        context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: ProjectReorderInput = parse_tool_input(request.input)?;
        let workspace_code = resolve_optional_workspace_code(&input.workspace_code, context)?;
        self.projects
            .reorder(&workspace_code, input.project_codes.clone())
            .map_err(project_tool_error)?;
        json_observation(
            self.name(),
            &serde_json::json!({
                "workspaceCode": workspace_code,
                "projectCodes": input.project_codes,
            }),
        )
    }
}
