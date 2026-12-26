mod automation;
mod common;
mod platform_mcp;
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
        automation::AutomationService, chat::ChatService, mcp::McpService,
        project::ProjectService, prompt::PromptService, resource::ResourceService,
        skill::SkillRegistryService, task::TaskService, topic::TopicService,
        variable::VariableService, workspace::WorkspaceService,
    },
    domain::agent::Tool,
};

pub(super) fn platform_business_tools(
    workspaces: WorkspaceService,
    automations: AutomationService,
    tasks: TaskService,
    skills: SkillRegistryService,
    variables: VariableService,
    resources: ResourceService,
    prompts: PromptService,
    mcp: McpService,
    chats: ChatService,
    projects: ProjectService,
    topics: TopicService,
) -> Vec<Arc<dyn Tool>> {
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
