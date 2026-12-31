mod automation;
mod common;
mod platform_mcp;
mod platform_notification;
mod platform_prompt;
mod platform_resource;
mod platform_variable;
mod project;
mod resource;
mod session;
mod skill;
mod task;
mod topic;
mod variable;
mod workspace;

use std::sync::Arc;

use crate::{
    application::{
        assistant::AssistantService, automation::AutomationService, chat::ChatService,
        mcp::McpService, project::ProjectService, prompt::PromptService,
        resource::ResourceService, skill::SkillRegistryService, task::TaskService,
        topic::TopicService, variable::VariableService, workspace::WorkspaceService,
    },
    domain::agent::Tool,
};

/// Application services shared by the platform business tool providers.
pub(super) struct PlatformToolServices {
    pub(super) workspaces: WorkspaceService,
    pub(super) automations: AutomationService,
    pub(super) tasks: TaskService,
    pub(super) skills: SkillRegistryService,
    pub(super) variables: VariableService,
    pub(super) resources: ResourceService,
    pub(super) prompts: PromptService,
    pub(super) mcp: McpService,
    pub(super) chats: ChatService,
    pub(super) projects: ProjectService,
    pub(super) topics: TopicService,
}

pub(super) fn platform_business_tools(services: PlatformToolServices) -> Vec<Arc<dyn Tool>> {
    let PlatformToolServices {
        workspaces,
        automations,
        tasks,
        skills,
        variables,
        resources,
        prompts,
        mcp,
        chats,
        projects,
        topics,
    } = services;
    let mut tools: Vec<Arc<dyn Tool>> = Vec::new();
    tools.extend(workspace::tools(workspaces));
    tools.extend(automation::tools(automations));
    tools.extend(task::tools(tasks));
    tools.extend(session::tools(chats));
    tools.extend(project::tools(projects.clone()));
    tools.extend(topic::tools(projects, topics));
    tools.extend(platform_mcp::tools(mcp));
    tools.extend(platform_prompt::tools(prompts));
    tools.extend(platform_resource::tools(resources.clone()));
    tools.extend(skill::tools(skills));
    tools.extend(platform_variable::tools(variables.clone()));
    tools.extend(variable::tools(variables));
    tools.extend(resource::tools(resources));
    tools
}

pub(super) fn platform_notification_tools(assistants: AssistantService) -> Vec<Arc<dyn Tool>> {
    platform_notification::tools(assistants)
}
