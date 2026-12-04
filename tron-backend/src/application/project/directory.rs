use crate::domain::{
    agent::{AgentExecutionScope, ApplicationDirectoryContext},
    project::ProjectError,
};

use super::ProjectService;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInstructionFile {
    pub path: String,
    pub content: String,
    pub truncated: bool,
}

/// Read-only local directory inspection; implementations must never change HEAD or cwd.
pub trait ApplicationDirectoryInspector: Send + Sync {
    fn inspect(&self, directory: &str) -> ApplicationDirectoryContext;
    fn list_child_git_directories(&self, _directory: &str) -> Vec<ApplicationDirectoryContext> {
        Vec::new()
    }
    fn instruction_files(&self, _directory: &str) -> Result<Vec<ProjectInstructionFile>, String> {
        Ok(Vec::new())
    }
    fn list_worktrees(&self, _directory: &str) -> Vec<crate::domain::agent::GitWorktreeContext> {
        Vec::new()
    }
}

impl ProjectService {
    pub fn with_directory_inspector(
        mut self,
        inspector: std::sync::Arc<dyn ApplicationDirectoryInspector>,
    ) -> Self {
        self.directory_inspector = Some(inspector);
        self
    }

    pub fn execution_scope(
        &self,
        workspace_code: &str,
        project_code: &str,
        task_code: Option<String>,
    ) -> Result<AgentExecutionScope, ProjectError> {
        let project = self.resolve_execution_context(workspace_code, project_code)?;
        Ok(AgentExecutionScope {
            project_code: Some(project.project_code),
            task_code,
            ..Default::default()
        })
    }
}
