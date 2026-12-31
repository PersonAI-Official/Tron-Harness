use std::sync::{Arc, Mutex};

use super::ApplicationDirectoryInspector;

use crate::{
    application::workspace::WorkspaceService,
    domain::project::{Project, ProjectError, ProjectStatus, ProjectView, validate_project_code},
    shared::{
        id::{IdGenerator, SnowflakedSnowflakeIdProvider},
        time::current_timestamp,
    },
};

#[derive(Debug, Clone)]
pub struct SaveProjectCommand {
    pub project_code: Option<String>,
    pub workspace_code: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct ProjectExecutionContext {
    pub project_code: String,
}

pub struct ProjectReadPage {
    pub total: usize,
    pub records: Vec<ProjectView>,
}

pub trait ProjectReadRepository: Send + Sync {
    /// Native count and bounded ordered page in a single storage snapshot.
    fn page_active(
        &self,
        workspace_code: &str,
        offset: usize,
        limit: usize,
    ) -> Result<ProjectReadPage, ProjectError>;
    fn list_active(&self, workspace_code: &str) -> Result<Vec<ProjectView>, ProjectError>;
}

pub trait ProjectRepository: Send {
    fn reader(&self) -> Arc<dyn ProjectReadRepository>;
    fn next_id(&mut self) -> Result<i64, ProjectError>;
    fn list_projects(&mut self, workspace_code: &str) -> Result<Vec<Project>, ProjectError>;
    fn get_project(&mut self, project_code: &str) -> Result<Project, ProjectError>;
    fn save_project(&mut self, project: &Project) -> Result<(), ProjectError>;
    fn reorder_projects(
        &mut self,
        workspace_code: &str,
        project_codes: &[String],
    ) -> Result<(), ProjectError>;
    fn archive_project(
        &mut self,
        project_code: &str,
        archived_at: &str,
    ) -> Result<(), ProjectError>;
}

#[derive(Clone)]
pub struct ProjectService {
    pub(super) directory_inspector: Option<Arc<dyn ApplicationDirectoryInspector>>,
    id_generator: Arc<dyn IdGenerator>,
    repository: Arc<Mutex<Box<dyn ProjectRepository>>>,
    reader: Arc<dyn ProjectReadRepository>,
    workspaces: WorkspaceService,
}

impl ProjectService {
    pub fn new(repository: impl ProjectRepository + 'static, workspaces: WorkspaceService) -> Self {
        let reader = repository.reader();
        Self {
            reader,
            directory_inspector: None,
            workspaces,
            id_generator: Arc::new(SnowflakedSnowflakeIdProvider::default()),
            repository: Arc::new(Mutex::new(Box::new(repository))),
        }
    }

    pub fn list(&self, workspace_code: &str) -> Result<Vec<ProjectView>, ProjectError> {
        self.active_workspace(workspace_code)?;
        self.reader.list_active(workspace_code)
    }

    pub fn page(
        &self,
        workspace_code: &str,
        current: usize,
        size: usize,
    ) -> Result<ProjectReadPage, ProjectError> {
        self.active_workspace(workspace_code)?;
        let size = size.clamp(1, 100);
        let offset = current.max(1).saturating_sub(1).saturating_mul(size);
        self.reader.page_active(workspace_code, offset, size)
    }

    pub fn get(&self, project_code: &str) -> Result<ProjectView, ProjectError> {
        validate_project_code(project_code)?;
        let project = {
            let mut repository = self
                .repository
                .lock()
                .expect("project repository mutex poisoned");
            repository.get_project(project_code)?
        };
        self.active_workspace(&project.workspace_code)?;
        if project.status != ProjectStatus::Active {
            return Err(ProjectError::Archived);
        }
        self.view(project)
    }

    pub fn save(&self, command: SaveProjectCommand) -> Result<ProjectView, ProjectError> {
        self.active_workspace(&command.workspace_code)?;
        let name = command.name.trim();
        if name.is_empty() {
            return Err(ProjectError::NameRequired);
        }
        let now = current_timestamp();
        let (id, project_code, sort_order, created_at) = match command.project_code {
            Some(code) => {
                validate_project_code(&code)?;
                let current = {
                    let mut repository = self
                        .repository
                        .lock()
                        .expect("project repository mutex poisoned");
                    repository.get_project(&code)?
                };
                if current.workspace_code != command.workspace_code {
                    return Err(ProjectError::WorkspaceInvalid);
                }
                if current.status != ProjectStatus::Active {
                    return Err(ProjectError::Archived);
                }
                (
                    current.id,
                    current.project_code,
                    current.sort_order,
                    current.created_at,
                )
            }
            None => {
                let id = self
                    .id_generator
                    .next_id()
                    .map_err(|_| ProjectError::StorageFailure)?
                    .value();
                (id, format!("PROJECT-{id}"), 0, now.clone())
            }
        };
        let project = Project {
            id,
            project_code: project_code.clone(),
            workspace_code: command.workspace_code,
            name: name.to_string(),
            status: ProjectStatus::Active,
            sort_order,
            created_at,
            updated_at: now,
            archived_at: None,
        };
        let saved = {
            let mut repository = self
                .repository
                .lock()
                .expect("project repository mutex poisoned");
            repository.save_project(&project)?;
            repository.get_project(&project_code)?
        };
        self.view(saved)
    }

    pub fn reorder(
        &self,
        workspace_code: &str,
        project_codes: Vec<String>,
    ) -> Result<(), ProjectError> {
        self.active_workspace(workspace_code)?;
        let mut seen = std::collections::HashSet::with_capacity(project_codes.len());
        for code in &project_codes {
            validate_project_code(code)?;
            if !seen.insert(code.as_str()) {
                return Err(ProjectError::OrderInvalid);
            }
        }
        if project_codes.is_empty() {
            return Ok(());
        }
        self.repository
            .lock()
            .expect("project repository mutex poisoned")
            .reorder_projects(workspace_code, &project_codes)
    }

    pub fn mutate_container(
        &self,
        project_code: &str,
        chats: &crate::application::chat::ChatService,
        mutation: crate::application::chat::ContainerMutation,
    ) -> Result<Vec<String>, ProjectContainerError> {
        let project = self
            .repository
            .lock()
            .expect("project repository mutex poisoned")
            .get_project(project_code)
            .map_err(ProjectContainerError::Project)?;
        self.active_workspace(&project.workspace_code)
            .map_err(ProjectContainerError::Project)?;
        chats
            .mutate_project(&project.workspace_code, project_code, mutation)
            .map_err(ProjectContainerError::Chat)
    }

    pub async fn mutate_container_async(
        &self,
        project_code: &str,
        chats: &crate::application::chat::ChatService,
        mutation: crate::application::chat::ContainerMutation,
    ) -> Result<Vec<String>, ProjectContainerError> {
        let project = {
            self.repository
                .lock()
                .expect("project repository mutex poisoned")
                .get_project(project_code)
                .map_err(ProjectContainerError::Project)?
        };
        self.active_workspace(&project.workspace_code)
            .map_err(ProjectContainerError::Project)?;
        chats
            .mutate_project_async(&project.workspace_code, project_code, mutation)
            .await
            .map_err(ProjectContainerError::Chat)
    }

    pub fn resolve_execution_context(
        &self,
        workspace_code: &str,
        project_code: &str,
    ) -> Result<ProjectExecutionContext, ProjectError> {
        let project = self.get(project_code)?;
        if project.workspace_code != workspace_code {
            return Err(ProjectError::WorkspaceInvalid);
        }
        Ok(ProjectExecutionContext {
            project_code: project.project_code,
        })
    }

    fn active_workspace(&self, workspace_code: &str) -> Result<(), ProjectError> {
        let active = self
            .workspaces
            .workspace_is_active(workspace_code.trim())
            .map_err(|_| ProjectError::WorkspaceInvalid)?;
        if !active {
            return Err(ProjectError::WorkspaceInvalid);
        }
        Ok(())
    }

    fn view(&self, project: Project) -> Result<ProjectView, ProjectError> {
        Ok(ProjectView {
            project_code: project.project_code,
            workspace_code: project.workspace_code,
            name: project.name,
            status: project.status,
            sort_order: project.sort_order,
            created_at: project.created_at,
            updated_at: project.updated_at,
            archived_at: project.archived_at,
        })
    }
}

pub enum ProjectContainerError {
    Project(ProjectError),
    Chat(crate::domain::chat::ChatError),
}
