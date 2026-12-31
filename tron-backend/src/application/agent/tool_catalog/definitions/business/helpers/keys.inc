use serde_json::{Value, json};

use crate::domain::agent::{ToolAvailabilityState, ToolOperationKind};

use super::super::{ToolCatalogDefinition, schema};

pub(super) fn definition(
    tool_code: &'static str,
    domain_code: &'static str,
    operation_kind: ToolOperationKind,
    input_schema: Value,
) -> ToolCatalogDefinition {
    ToolCatalogDefinition {
        tool_code,
        tool_name: tool_code.replace('.', "_"),
        domain_code,
        category_code: if tool_code.starts_with("assistant.") { "tron.assistant" } else { "tron.platform" },
        name_i18n_key: tool_key(tool_code, "name"),
        description_i18n_key: tool_key(tool_code, "description"),
        operation_kind,
        input_schema,
        module_owner: domain_code.strip_prefix("harness_").unwrap_or(domain_code),
        availability_state: ToolAvailabilityState::Available,
        sample_result_summary_i18n_key: tool_key(tool_code, "sampleResultSummary"),
    }
}

fn tool_key(tool_code: &'static str, suffix: &'static str) -> &'static str {
    match (tool_code, suffix) {
        ("assistant.soul_read", "name") => "agent.toolCatalog.tools.assistant.soul_read.name",
        ("assistant.soul_read", "description") => "agent.toolCatalog.tools.assistant.soul_read.description",
        ("assistant.soul_read", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.soul_read.sampleResultSummary",
        ("assistant.soul_update", "name") => "agent.toolCatalog.tools.assistant.soul_update.name",
        ("assistant.soul_update", "description") => "agent.toolCatalog.tools.assistant.soul_update.description",
        ("assistant.soul_update", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.soul_update.sampleResultSummary",
        ("assistant.work_change", "name") => "agent.toolCatalog.tools.assistant.work_change.name",
        ("assistant.work_change", "description") => "agent.toolCatalog.tools.assistant.work_change.description",
        ("assistant.work_change", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.work_change.sampleResultSummary",
        ("assistant.workspace_task_inspect", "name") => "agent.toolCatalog.tools.assistant.workspace_task_inspect.name",
        ("assistant.workspace_task_inspect", "description") => "agent.toolCatalog.tools.assistant.workspace_task_inspect.description",
        ("assistant.workspace_task_inspect", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.workspace_task_inspect.sampleResultSummary",
        ("assistant.workspace_task_execute", "name") => "agent.toolCatalog.tools.assistant.workspace_task_execute.name",
        ("assistant.workspace_task_execute", "description") => "agent.toolCatalog.tools.assistant.workspace_task_execute.description",
        ("assistant.workspace_task_execute", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.workspace_task_execute.sampleResultSummary",
        ("assistant.workspace_task_resume", "name") => "agent.toolCatalog.tools.assistant.workspace_task_resume.name",
        ("assistant.workspace_task_resume", "description") => "agent.toolCatalog.tools.assistant.workspace_task_resume.description",
        ("assistant.workspace_task_resume", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.workspace_task_resume.sampleResultSummary",
        ("assistant.notify", "name") => "agent.toolCatalog.tools.assistant.notify.name",
        ("assistant.notify", "description") => "agent.toolCatalog.tools.assistant.notify.description",
        ("assistant.notify", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.notify.sampleResultSummary",
        ("workspace.page", "name") => "agent.toolCatalog.tools.workspace.page.name",
        ("workspace.page", "description") => "agent.toolCatalog.tools.workspace.page.description",
        ("workspace.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.workspace.page.sampleResultSummary"
        }
        ("workspace.get", "name") => "agent.toolCatalog.tools.workspace.get.name",
        ("workspace.get", "description") => "agent.toolCatalog.tools.workspace.get.description",
        ("workspace.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.workspace.get.sampleResultSummary"
        }
        ("session.page", "name") => "agent.toolCatalog.tools.session.page.name",
        ("session.page", "description") => "agent.toolCatalog.tools.session.page.description",
        ("session.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.page.sampleResultSummary"
        }
        ("session.get", "name") => "agent.toolCatalog.tools.session.get.name",
        ("session.get", "description") => "agent.toolCatalog.tools.session.get.description",
        ("session.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.get.sampleResultSummary"
        }
        ("session.messages", "name") => "agent.toolCatalog.tools.session.messages.name",
        ("session.messages", "description") => "agent.toolCatalog.tools.session.messages.description",
        ("session.messages", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.messages.sampleResultSummary"
        }
        ("session.create", "name") => "agent.toolCatalog.tools.session.create.name",
        ("session.create", "description") => "agent.toolCatalog.tools.session.create.description",
        ("session.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.create.sampleResultSummary"
        }
        ("session.update", "name") => "agent.toolCatalog.tools.session.update.name",
        ("session.update", "description") => "agent.toolCatalog.tools.session.update.description",
        ("session.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.update.sampleResultSummary"
        }
        ("session.move", "name") => "agent.toolCatalog.tools.session.move.name",
        ("session.move", "description") => "agent.toolCatalog.tools.session.move.description",
        ("session.move", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.move.sampleResultSummary"
        }
        ("session.archive", "name") => "agent.toolCatalog.tools.session.archive.name",
        ("session.archive", "description") => "agent.toolCatalog.tools.session.archive.description",
        ("session.archive", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.archive.sampleResultSummary"
        }
        ("session.restore", "name") => "agent.toolCatalog.tools.session.restore.name",
        ("session.restore", "description") => "agent.toolCatalog.tools.session.restore.description",
        ("session.restore", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.restore.sampleResultSummary"
        }
        ("session.delete", "name") => "agent.toolCatalog.tools.session.delete.name",
        ("session.delete", "description") => "agent.toolCatalog.tools.session.delete.description",
        ("session.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.session.delete.sampleResultSummary"
        }
        ("project.page", "name") => "agent.toolCatalog.tools.project.page.name",
        ("project.page", "description") => "agent.toolCatalog.tools.project.page.description",
        ("project.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.project.page.sampleResultSummary"
        }
        ("project.get", "name") => "agent.toolCatalog.tools.project.get.name",
        ("project.get", "description") => "agent.toolCatalog.tools.project.get.description",
        ("project.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.project.get.sampleResultSummary"
        }
        ("project.create", "name") => "agent.toolCatalog.tools.project.create.name",
        ("project.create", "description") => "agent.toolCatalog.tools.project.create.description",
        ("project.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.project.create.sampleResultSummary"
        }
        ("project.update", "name") => "agent.toolCatalog.tools.project.update.name",
        ("project.update", "description") => "agent.toolCatalog.tools.project.update.description",
        ("project.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.project.update.sampleResultSummary"
        }
        ("project.reorder", "name") => "agent.toolCatalog.tools.project.reorder.name",
        ("project.reorder", "description") => "agent.toolCatalog.tools.project.reorder.description",
        ("project.reorder", "sampleResultSummary") => {
            "agent.toolCatalog.tools.project.reorder.sampleResultSummary"
        }
        ("topic.create", "name") => "agent.toolCatalog.tools.topic.create.name",
        ("topic.create", "description") => "agent.toolCatalog.tools.topic.create.description",
        ("topic.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.topic.create.sampleResultSummary"
        }
        ("topic.save_notes", "name") => "agent.toolCatalog.tools.topic.save_notes.name",
        ("topic.save_notes", "description") => "agent.toolCatalog.tools.topic.save_notes.description",
        ("topic.save_notes", "sampleResultSummary") => {
            "agent.toolCatalog.tools.topic.save_notes.sampleResultSummary"
        }
        ("topic.add_reference", "name") => "agent.toolCatalog.tools.topic.add_reference.name",
        ("topic.add_reference", "description") => {
            "agent.toolCatalog.tools.topic.add_reference.description"
        }
        ("topic.add_reference", "sampleResultSummary") => {
            "agent.toolCatalog.tools.topic.add_reference.sampleResultSummary"
        }
        ("topic.remove_reference", "name") => "agent.toolCatalog.tools.topic.remove_reference.name",
        ("topic.remove_reference", "description") => {
            "agent.toolCatalog.tools.topic.remove_reference.description"
        }
        ("topic.remove_reference", "sampleResultSummary") => {
            "agent.toolCatalog.tools.topic.remove_reference.sampleResultSummary"
        }
        ("automation.page", "name") => "agent.toolCatalog.tools.automation.page.name",
        ("automation.page", "description") => "agent.toolCatalog.tools.automation.page.description",
        ("automation.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.automation.page.sampleResultSummary"
        }
        ("automation.get", "name") => "agent.toolCatalog.tools.automation.get.name",
        ("automation.get", "description") => "agent.toolCatalog.tools.automation.get.description",
        ("automation.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.automation.get.sampleResultSummary"
        }
        ("automation.create", "name") => "agent.toolCatalog.tools.automation.create.name",
        ("automation.create", "description") => {
            "agent.toolCatalog.tools.automation.create.description"
        }
        ("automation.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.automation.create.sampleResultSummary"
        }
        ("automation.update", "name") => "agent.toolCatalog.tools.automation.update.name",
        ("automation.update", "description") => {
            "agent.toolCatalog.tools.automation.update.description"
        }
        ("automation.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.automation.update.sampleResultSummary"
        }
        ("automation.delete", "name") => "agent.toolCatalog.tools.automation.delete.name",
        ("automation.delete", "description") => {
            "agent.toolCatalog.tools.automation.delete.description"
        }
        ("automation.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.automation.delete.sampleResultSummary"
        }
        ("automation.restore", "name") => "agent.toolCatalog.tools.automation.restore.name",
        ("automation.restore", "description") => {
            "agent.toolCatalog.tools.automation.restore.description"
        }
        ("automation.restore", "sampleResultSummary") => {
            "agent.toolCatalog.tools.automation.restore.sampleResultSummary"
        }
        ("automation.execute", "name") => "agent.toolCatalog.tools.automation.execute.name",
        ("automation.execute", "description") => {
            "agent.toolCatalog.tools.automation.execute.description"
        }
        ("automation.execute", "sampleResultSummary") => {
            "agent.toolCatalog.tools.automation.execute.sampleResultSummary"
        }
        ("assistant.notification_page", "name") => "agent.toolCatalog.tools.assistant.notification_page.name",
        ("assistant.notification_page", "description") => "agent.toolCatalog.tools.assistant.notification_page.description",
        ("assistant.notification_page", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.notification_page.sampleResultSummary",
        ("assistant.notification_get", "name") => "agent.toolCatalog.tools.assistant.notification_get.name",
        ("assistant.notification_get", "description") => "agent.toolCatalog.tools.assistant.notification_get.description",
        ("assistant.notification_get", "sampleResultSummary") => "agent.toolCatalog.tools.assistant.notification_get.sampleResultSummary",
        ("task.get", "name") => "agent.toolCatalog.tools.task.get.name",
        ("task.get", "description") => "agent.toolCatalog.tools.task.get.description",
        ("task.get", "sampleResultSummary") => "agent.toolCatalog.tools.task.get.sampleResultSummary",
        ("task.page", "name") => "agent.toolCatalog.tools.task.page.name",
        ("task.page", "description") => "agent.toolCatalog.tools.task.page.description",
        ("task.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.task.page.sampleResultSummary"
        }
        ("task.create", "name") => "agent.toolCatalog.tools.task.create.name",
        ("task.create", "description") => "agent.toolCatalog.tools.task.create.description",
        ("task.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.task.create.sampleResultSummary"
        }
        ("task.update", "name") => "agent.toolCatalog.tools.task.update.name",
        ("task.update", "description") => "agent.toolCatalog.tools.task.update.description",
        ("task.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.task.update.sampleResultSummary"
        }
        ("task.delete", "name") => "agent.toolCatalog.tools.task.delete.name",
        ("task.delete", "description") => "agent.toolCatalog.tools.task.delete.description",
        ("task.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.task.delete.sampleResultSummary"
        }
        ("task.restore", "name") => "agent.toolCatalog.tools.task.restore.name",
        ("task.restore", "description") => "agent.toolCatalog.tools.task.restore.description",
        ("task.restore", "sampleResultSummary") => {
            "agent.toolCatalog.tools.task.restore.sampleResultSummary"
        }
        ("skill.page", "name") => "agent.toolCatalog.tools.skill.page.name",
        ("skill.page", "description") => "agent.toolCatalog.tools.skill.page.description",
        ("skill.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.skill.page.sampleResultSummary"
        }
        ("skill.view", "name") => "agent.toolCatalog.tools.skill.view.name",
        ("skill.view", "description") => "agent.toolCatalog.tools.skill.view.description",
        ("skill.view", "sampleResultSummary") => {
            "agent.toolCatalog.tools.skill.view.sampleResultSummary"
        }
        ("variable.page", "name") => "agent.toolCatalog.tools.variable.page.name",
        ("variable.page", "description") => "agent.toolCatalog.tools.variable.page.description",
        ("variable.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.variable.page.sampleResultSummary"
        }
        ("variable.create", "name") => "agent.toolCatalog.tools.variable.create.name",
        ("variable.create", "description") => "agent.toolCatalog.tools.variable.create.description",
        ("variable.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.variable.create.sampleResultSummary"
        }
        ("variable.update", "name") => "agent.toolCatalog.tools.variable.update.name",
        ("variable.update", "description") => "agent.toolCatalog.tools.variable.update.description",
        ("variable.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.variable.update.sampleResultSummary"
        }
        ("variable.delete", "name") => "agent.toolCatalog.tools.variable.delete.name",
        ("variable.delete", "description") => "agent.toolCatalog.tools.variable.delete.description",
        ("variable.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.variable.delete.sampleResultSummary"
        }
        ("platform.variable.page", "name") => "agent.toolCatalog.tools.platform.variable.page.name",
        ("platform.variable.page", "description") => {
            "agent.toolCatalog.tools.platform.variable.page.description"
        }
        ("platform.variable.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.variable.page.sampleResultSummary"
        }
        ("platform.variable.create", "name") => {
            "agent.toolCatalog.tools.platform.variable.create.name"
        }
        ("platform.variable.create", "description") => {
            "agent.toolCatalog.tools.platform.variable.create.description"
        }
        ("platform.variable.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.variable.create.sampleResultSummary"
        }
        ("platform.variable.update", "name") => {
            "agent.toolCatalog.tools.platform.variable.update.name"
        }
        ("platform.variable.update", "description") => {
            "agent.toolCatalog.tools.platform.variable.update.description"
        }
        ("platform.variable.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.variable.update.sampleResultSummary"
        }
        ("platform.variable.delete", "name") => {
            "agent.toolCatalog.tools.platform.variable.delete.name"
        }
        ("platform.variable.delete", "description") => {
            "agent.toolCatalog.tools.platform.variable.delete.description"
        }
        ("platform.variable.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.variable.delete.sampleResultSummary"
        }
        ("platform.prompt.page", "name") => "agent.toolCatalog.tools.platform.prompt.page.name",
        ("platform.prompt.page", "description") => {
            "agent.toolCatalog.tools.platform.prompt.page.description"
        }
        ("platform.prompt.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.prompt.page.sampleResultSummary"
        }
        ("platform.prompt.get", "name") => "agent.toolCatalog.tools.platform.prompt.get.name",
        ("platform.prompt.get", "description") => {
            "agent.toolCatalog.tools.platform.prompt.get.description"
        }
        ("platform.prompt.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.prompt.get.sampleResultSummary"
        }
        ("platform.prompt.create", "name") => "agent.toolCatalog.tools.platform.prompt.create.name",
        ("platform.prompt.create", "description") => {
            "agent.toolCatalog.tools.platform.prompt.create.description"
        }
        ("platform.prompt.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.prompt.create.sampleResultSummary"
        }
        ("platform.prompt.update", "name") => "agent.toolCatalog.tools.platform.prompt.update.name",
        ("platform.prompt.update", "description") => {
            "agent.toolCatalog.tools.platform.prompt.update.description"
        }
        ("platform.prompt.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.prompt.update.sampleResultSummary"
        }
        ("platform.prompt.delete", "name") => "agent.toolCatalog.tools.platform.prompt.delete.name",
        ("platform.prompt.delete", "description") => {
            "agent.toolCatalog.tools.platform.prompt.delete.description"
        }
        ("platform.prompt.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.prompt.delete.sampleResultSummary"
        }
        ("platform.mcp.page", "name") => "agent.toolCatalog.tools.platform.mcp.page.name",
        ("platform.mcp.page", "description") => {
            "agent.toolCatalog.tools.platform.mcp.page.description"
        }
        ("platform.mcp.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.mcp.page.sampleResultSummary"
        }
        ("platform.mcp.get", "name") => "agent.toolCatalog.tools.platform.mcp.get.name",
        ("platform.mcp.get", "description") => {
            "agent.toolCatalog.tools.platform.mcp.get.description"
        }
        ("platform.mcp.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.mcp.get.sampleResultSummary"
        }
        ("platform.mcp.create", "name") => "agent.toolCatalog.tools.platform.mcp.create.name",
        ("platform.mcp.create", "description") => {
            "agent.toolCatalog.tools.platform.mcp.create.description"
        }
        ("platform.mcp.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.mcp.create.sampleResultSummary"
        }
        ("platform.mcp.update", "name") => "agent.toolCatalog.tools.platform.mcp.update.name",
        ("platform.mcp.update", "description") => {
            "agent.toolCatalog.tools.platform.mcp.update.description"
        }
        ("platform.mcp.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.mcp.update.sampleResultSummary"
        }
        ("platform.mcp.delete", "name") => "agent.toolCatalog.tools.platform.mcp.delete.name",
        ("platform.mcp.delete", "description") => {
            "agent.toolCatalog.tools.platform.mcp.delete.description"
        }
        ("platform.mcp.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.mcp.delete.sampleResultSummary"
        }
        ("platform.notification.page", "name") => {
            "agent.toolCatalog.tools.platform.notification.page.name"
        }
        ("platform.notification.page", "description") => {
            "agent.toolCatalog.tools.platform.notification.page.description"
        }
        ("platform.notification.page", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.notification.page.sampleResultSummary"
        }
        ("platform.notification.get", "name") => {
            "agent.toolCatalog.tools.platform.notification.get.name"
        }
        ("platform.notification.get", "description") => {
            "agent.toolCatalog.tools.platform.notification.get.description"
        }
        ("platform.notification.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.notification.get.sampleResultSummary"
        }
        ("platform.notification.update", "name") => {
            "agent.toolCatalog.tools.platform.notification.update.name"
        }
        ("platform.notification.update", "description") => {
            "agent.toolCatalog.tools.platform.notification.update.description"
        }
        ("platform.notification.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.notification.update.sampleResultSummary"
        }
        ("platform.notification.delete", "name") => {
            "agent.toolCatalog.tools.platform.notification.delete.name"
        }
        ("platform.notification.delete", "description") => {
            "agent.toolCatalog.tools.platform.notification.delete.description"
        }
        ("platform.notification.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.notification.delete.sampleResultSummary"
        }
        ("platform.notification.delete_archived", "name") => {
            "agent.toolCatalog.tools.platform.notification.delete_archived.name"
        }
        ("platform.notification.delete_archived", "description") => {
            "agent.toolCatalog.tools.platform.notification.delete_archived.description"
        }
        ("platform.notification.delete_archived", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.notification.delete_archived.sampleResultSummary"
        }
        ("platform.resource.query", "name") => {
            "agent.toolCatalog.tools.platform.resource.query.name"
        }
        ("platform.resource.query", "description") => {
            "agent.toolCatalog.tools.platform.resource.query.description"
        }
        ("platform.resource.query", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.resource.query.sampleResultSummary"
        }
        ("platform.resource.get", "name") => "agent.toolCatalog.tools.platform.resource.get.name",
        ("platform.resource.get", "description") => {
            "agent.toolCatalog.tools.platform.resource.get.description"
        }
        ("platform.resource.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.resource.get.sampleResultSummary"
        }
        ("platform.resource.create", "name") => {
            "agent.toolCatalog.tools.platform.resource.create.name"
        }
        ("platform.resource.create", "description") => {
            "agent.toolCatalog.tools.platform.resource.create.description"
        }
        ("platform.resource.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.resource.create.sampleResultSummary"
        }
        ("platform.resource.update", "name") => {
            "agent.toolCatalog.tools.platform.resource.update.name"
        }
        ("platform.resource.update", "description") => {
            "agent.toolCatalog.tools.platform.resource.update.description"
        }
        ("platform.resource.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.resource.update.sampleResultSummary"
        }
        ("platform.resource.delete", "name") => {
            "agent.toolCatalog.tools.platform.resource.delete.name"
        }
        ("platform.resource.delete", "description") => {
            "agent.toolCatalog.tools.platform.resource.delete.description"
        }
        ("platform.resource.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.resource.delete.sampleResultSummary"
        }
        ("platform.resource.binary", "name") => {
            "agent.toolCatalog.tools.platform.resource.binary.name"
        }
        ("platform.resource.binary", "description") => {
            "agent.toolCatalog.tools.platform.resource.binary.description"
        }
        ("platform.resource.binary", "sampleResultSummary") => {
            "agent.toolCatalog.tools.platform.resource.binary.sampleResultSummary"
        }
        ("resource.query", "name") => "agent.toolCatalog.tools.resource.query.name",
        ("resource.query", "description") => "agent.toolCatalog.tools.resource.query.description",
        ("resource.query", "sampleResultSummary") => {
            "agent.toolCatalog.tools.resource.query.sampleResultSummary"
        }
        ("resource.get", "name") => "agent.toolCatalog.tools.resource.get.name",
        ("resource.get", "description") => "agent.toolCatalog.tools.resource.get.description",
        ("resource.get", "sampleResultSummary") => {
            "agent.toolCatalog.tools.resource.get.sampleResultSummary"
        }
        ("resource.create", "name") => "agent.toolCatalog.tools.resource.create.name",
        ("resource.create", "description") => "agent.toolCatalog.tools.resource.create.description",
        ("resource.create", "sampleResultSummary") => {
            "agent.toolCatalog.tools.resource.create.sampleResultSummary"
        }
        ("resource.update", "name") => "agent.toolCatalog.tools.resource.update.name",
        ("resource.update", "description") => "agent.toolCatalog.tools.resource.update.description",
        ("resource.update", "sampleResultSummary") => {
            "agent.toolCatalog.tools.resource.update.sampleResultSummary"
        }
        ("resource.delete", "name") => "agent.toolCatalog.tools.resource.delete.name",
        ("resource.delete", "description") => "agent.toolCatalog.tools.resource.delete.description",
        ("resource.delete", "sampleResultSummary") => {
            "agent.toolCatalog.tools.resource.delete.sampleResultSummary"
        }
        ("resource.binary", "name") => "agent.toolCatalog.tools.resource.binary.name",
        ("resource.binary", "description") => "agent.toolCatalog.tools.resource.binary.description",
        ("resource.binary", "sampleResultSummary") => {
            "agent.toolCatalog.tools.resource.binary.sampleResultSummary"
        }
        _ => "agent.toolCatalog.tools.unknown.name",
    }
}
