fn workspace_page_definition() -> ToolCatalogDefinition {
    definition(
        "workspace.page",
        "harness_workspace",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.workspace.page.description",
            json!([{ "current": 1, "size": 20, "includeArchived": false, "search": "tron", "rootOnly": true }]),
            json!({
                "type": "object",
                "properties": page_properties(json!({
                    "includeArchived": { "type": "boolean", "default": false, "x-i18n-description-key": "agent.toolCatalog.tools.workspace.page.params.includeArchived" },
                    "search": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.workspace.page.params.search" },
                    "rootOnly": { "type": "boolean", "default": true, "x-i18n-description-key": "agent.toolCatalog.tools.workspace.page.params.rootOnly" }
                })),
                "additionalProperties": false
            }),
        ),
    )
}

fn workspace_get_definition() -> ToolCatalogDefinition {
    definition(
        "workspace.get",
        "harness_workspace",
        ToolOperationKind::Query,
        workspace_code_schema(
            "agent.toolCatalog.tools.workspace.get.description",
            json!([{}]),
        ),
    )
}

fn session_page_definition() -> ToolCatalogDefinition {
    definition(
        "session.page",
        "harness_session",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.session.page.description",
            json!([{ "current": 1, "size": 20, "search": "release", "projectCode": "TPC-1", "includeArchived": false }]),
            workspace_scoped_page_schema(json!({
                "search": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.page.params.search" },
                "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.projectCode" },
                "directoryCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.directoryCode" },
                "sourceType": { "type": "string", "enum": ["manual", "task", "automation"], "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.sourceType" },
                "status": { "type": "string", "enum": ["active", "archived"], "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.status" },
                "includeArchived": { "type": "boolean", "default": false, "x-i18n-description-key": "agent.toolCatalog.common.params.includeArchived" }
            })),
        ),
    )
}

fn session_get_definition() -> ToolCatalogDefinition {
    session_code_definition("session.get", ToolOperationKind::Query)
}

fn session_messages_definition() -> ToolCatalogDefinition {
    definition(
        "session.messages",
        "harness_session",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.session.messages.description",
            json!([{ "sessionCode": "SES-1", "current": 1, "size": 50 }]),
            json!({
                "type": "object",
                "required": ["sessionCode"],
                "properties": page_properties(json!({
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "sessionCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.sessionCode" }
                })),
                "additionalProperties": false
            }),
        ),
    )
}

fn session_create_definition() -> ToolCatalogDefinition {
    definition(
        "session.create",
        "harness_session",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.session.create.description",
            json!([{ "title": "Release checklist", "projectCode": "TPC-1" }]),
            json!({
                "type": "object",
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "title": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.title" },
                    "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.projectCode" },
                    "directoryCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.directoryCode" },
                    "workingDirectoryCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.workingDirectoryCode" },
                    "taskCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.taskCode" },
                    "agentCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.agentCode" },
                    "sourceType": { "type": "string", "enum": ["manual", "task", "automation"], "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.sourceType" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn session_update_definition() -> ToolCatalogDefinition {
    definition(
        "session.update",
        "harness_session",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.session.update.description",
            json!([{ "sessionCode": "SES-1", "title": "Updated session title" }]),
            json!({
                "type": "object",
                "required": ["sessionCode"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "sessionCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.sessionCode" },
                    "title": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.title" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn session_move_definition() -> ToolCatalogDefinition {
    definition(
        "session.move",
        "harness_session",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.session.move.description",
            json!([{ "sessionCode": "SES-1", "projectCode": "TPC-2" }]),
            json!({
                "type": "object",
                "required": ["sessionCode"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "sessionCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.sessionCode" },
                    "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.projectCode" },
                    "directoryCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.directoryCode" },
                    "workingDirectoryCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.workingDirectoryCode" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn session_archive_definition() -> ToolCatalogDefinition {
    session_code_definition("session.archive", ToolOperationKind::Command)
}

fn session_restore_definition() -> ToolCatalogDefinition {
    session_code_definition("session.restore", ToolOperationKind::Command)
}

fn session_delete_definition() -> ToolCatalogDefinition {
    session_code_definition("session.delete", ToolOperationKind::Command)
}

fn project_page_definition() -> ToolCatalogDefinition {
    definition(
        "project.page",
        "harness_project",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.project.page.description",
            json!([{ "current": 1, "size": 20, "search": "release" }]),
            workspace_scoped_page_schema(json!({
                "search": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.project.page.params.search" }
            })),
        ),
    )
}

fn project_get_definition() -> ToolCatalogDefinition {
    definition(
        "project.get",
        "harness_project",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.project.get.description",
            json!([{ "projectCode": "PROJECT-1" }]),
            json!({
                "type": "object",
                "required": ["projectCode"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.project.common.params.projectCode" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn project_create_definition() -> ToolCatalogDefinition {
    definition(
        "project.create",
        "harness_project",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.project.create.description",
            json!([{ "name": "Q1 Release" }]),
            json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "name": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.project.common.params.name" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn project_update_definition() -> ToolCatalogDefinition {
    definition(
        "project.update",
        "harness_project",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.project.update.description",
            json!([{ "projectCode": "PROJECT-1", "name": "Q1 Release v2" }]),
            json!({
                "type": "object",
                "required": ["projectCode", "name"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.project.common.params.projectCode" },
                    "name": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.project.common.params.name" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn project_reorder_definition() -> ToolCatalogDefinition {
    definition(
        "project.reorder",
        "harness_project",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.project.reorder.description",
            json!([{ "projectCodes": ["PROJECT-2", "PROJECT-1"] }]),
            json!({
                "type": "object",
                "required": ["projectCodes"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "projectCodes": {
                        "type": "array",
                        "items": { "type": "string" },
                        "x-i18n-description-key": "agent.toolCatalog.tools.project.reorder.params.projectCodes"
                    }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn topic_create_definition() -> ToolCatalogDefinition {
    definition(
        "topic.create",
        "harness_topic",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.topic.create.description",
            json!([{ "name": "API Migration", "notes": "Track endpoints and rollout." }]),
            json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "name": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.name" },
                    "notes": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.notes" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn topic_save_notes_definition() -> ToolCatalogDefinition {
    definition(
        "topic.save_notes",
        "harness_topic",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.topic.save_notes.description",
            json!([{ "projectCode": "PROJECT-1", "revision": 1, "notes": "Updated notes." }]),
            json!({
                "type": "object",
                "required": ["projectCode", "revision", "notes"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.projectCode" },
                    "revision": { "type": "integer", "minimum": 0, "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.revision" },
                    "notes": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.notes" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn topic_add_reference_definition() -> ToolCatalogDefinition {
    definition(
        "topic.add_reference",
        "harness_topic",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.topic.add_reference.description",
            json!([{ "projectCode": "PROJECT-1", "revision": 1, "kind": "directory", "targetCode": "DIR-1", "label": "Backend" }]),
            json!({
                "type": "object",
                "required": ["projectCode", "revision", "kind", "targetCode", "label"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.projectCode" },
                    "revision": { "type": "integer", "minimum": 0, "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.revision" },
                    "kind": { "type": "string", "enum": ["directory", "repository", "resource"], "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.kind" },
                    "targetCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.targetCode" },
                    "label": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.label" },
                    "connectionCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.connectionCode" },
                    "url": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.url" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn topic_remove_reference_definition() -> ToolCatalogDefinition {
    definition(
        "topic.remove_reference",
        "harness_topic",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.topic.remove_reference.description",
            json!([{ "projectCode": "PROJECT-1", "revision": 1, "referenceCode": "REF-1" }]),
            json!({
                "type": "object",
                "required": ["projectCode", "revision", "referenceCode"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "projectCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.projectCode" },
                    "revision": { "type": "integer", "minimum": 0, "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.revision" },
                    "referenceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.topic.common.params.referenceCode" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn session_code_definition(
    tool_code: &'static str,
    operation_kind: ToolOperationKind,
) -> ToolCatalogDefinition {
    definition(
        tool_code,
        "harness_session",
        operation_kind,
        schema(
            match tool_code {
                "session.get" => "agent.toolCatalog.tools.session.get.description",
                "session.archive" => "agent.toolCatalog.tools.session.archive.description",
                "session.restore" => "agent.toolCatalog.tools.session.restore.description",
                "session.delete" => "agent.toolCatalog.tools.session.delete.description",
                _ => "agent.toolCatalog.tools.session.get.description",
            },
            json!([{ "sessionCode": "SES-1" }]),
            json!({
                "type": "object",
                "required": ["sessionCode"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "sessionCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.session.common.params.sessionCode" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn automation_page_definition() -> ToolCatalogDefinition {
    definition(
        "automation.page",
        "harness_automation",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.automation.page.description",
            json!([{ "current": 1, "size": 20, "search": "digest", "status": "active", "includeArchived": false }]),
            workspace_scoped_page_schema(json!({
                "search": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.page.params.search" },
                "status": { "type": "string", "enum": ["active", "paused", "archived"], "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.status" },
                "includeArchived": { "type": "boolean", "default": false, "x-i18n-description-key": "agent.toolCatalog.common.params.includeArchived" }
            })),
        ),
    )
}

fn automation_get_definition() -> ToolCatalogDefinition {
    automation_code_definition("automation.get", ToolOperationKind::Query)
}

fn automation_create_definition() -> ToolCatalogDefinition {
    definition(
        "automation.create",
        "harness_automation",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.automation.create.description",
            json!([{ "name": "Daily digest", "agentCode": "main-agent", "modelCode": "MODEL-1", "prompt": "Summarize workspace progress.", "cronExpression": "0 9 * * *", "status": "paused" }]),
            automation_mutation_schema(true),
        ),
    )
}

fn automation_update_definition() -> ToolCatalogDefinition {
    definition(
        "automation.update",
        "harness_automation",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.automation.update.description",
            json!([{ "automationCode": "AUT-1", "name": "Daily release digest", "agentCode": "main-agent", "modelCode": "MODEL-1", "status": "active" }]),
            automation_mutation_schema(false),
        ),
    )
}

fn automation_delete_definition() -> ToolCatalogDefinition {
    automation_code_definition("automation.delete", ToolOperationKind::Command)
}

fn automation_restore_definition() -> ToolCatalogDefinition {
    automation_code_definition("automation.restore", ToolOperationKind::Command)
}

fn automation_execute_definition() -> ToolCatalogDefinition {
    automation_code_definition("automation.execute", ToolOperationKind::Command)
}

fn automation_code_definition(
    tool_code: &'static str,
    operation_kind: ToolOperationKind,
) -> ToolCatalogDefinition {
    definition(
        tool_code,
        "harness_automation",
        operation_kind,
        schema(
            match tool_code {
                "automation.get" => "agent.toolCatalog.tools.automation.get.description",
                "automation.delete" => "agent.toolCatalog.tools.automation.delete.description",
                "automation.restore" => "agent.toolCatalog.tools.automation.restore.description",
                "automation.execute" => "agent.toolCatalog.tools.automation.execute.description",
                _ => "agent.toolCatalog.tools.automation.get.description",
            },
            json!([{ "automationCode": "AUT-1" }]),
            json!({
                "type": "object",
                "required": ["automationCode"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "automationCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.automationCode" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn automation_mutation_schema(create: bool) -> serde_json::Value {
    let required = if create {
        json!(["name", "prompt", "cronExpression"])
    } else {
        json!(["automationCode"])
    };
    let mut value = json!({
        "type": "object",
        "required": required,
        "properties": {
            "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
            "name": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.name" },
            "description": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.description" },
            "agentCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.agentCode" },
            "modelCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.modelCode" },
            "prompt": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.prompt" },
            "cronExpression": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.cronExpression" },
            "timezone": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.timezone" },
            "status": { "type": "string", "enum": ["active", "paused", "archived"], "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.status" }
        },
        "additionalProperties": false
    });
    if !create
        && let serde_json::Value::Object(map) = &mut value
            && let Some(serde_json::Value::Object(properties)) = map.get_mut("properties") {
                properties.insert(
                    "automationCode".to_string(),
                    json!({ "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.automation.common.params.automationCode" }),
                );
            }
    value
}

fn task_page_definition() -> ToolCatalogDefinition {
    definition(
        "task.page",
        "harness_task",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.task.page.description",
            json!([{ "current": 1, "size": 20, "search": "agent", "status": "open" }]),
            workspace_scoped_page_schema(json!({
                "search": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.page.params.search" },
                "status": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.page.params.status" },
                "priority": { "type": "string", "enum": ["low", "medium", "high", "extra_high"], "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.priority" },
                "taskType": { "type": "string", "enum": ["general", "feature", "bug"], "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.taskType" },
                "sourceType": { "type": "string", "enum": ["internal", "github", "gitlab"], "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.sourceType" },
                "assigneeUserCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.page.params.assigneeUserCode" },
                "parentTaskCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.parentTaskCode" },
                "includeArchived": { "type": "boolean", "default": false, "x-i18n-description-key": "agent.toolCatalog.common.params.includeArchived" }
            })),
        ),
    )
}

fn task_create_definition() -> ToolCatalogDefinition {
    definition(
        "task.create",
        "harness_task",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.task.create.description",
            json!([{ "title": "Implement platform tools", "priority": "high", "taskType": "feature", "sourceType": "internal" }]),
            task_mutation_schema(true),
        ),
    )
}

fn task_update_definition() -> ToolCatalogDefinition {
    definition(
        "task.update",
        "harness_task",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.task.update.description",
            json!([{ "taskCode": "TSK-1", "title": "Updated title", "status": "in_progress", "progress": 40 }]),
            task_mutation_schema(false),
        ),
    )
}

fn task_delete_definition() -> ToolCatalogDefinition {
    task_code_definition("task.delete", ToolOperationKind::Command)
}

fn task_restore_definition() -> ToolCatalogDefinition {
    task_code_definition("task.restore", ToolOperationKind::Command)
}

fn assistant_notify_definition() -> ToolCatalogDefinition {
    definition("assistant.notify", "assistant_notification", ToolOperationKind::Command,
        schema("agent.toolCatalog.tools.assistant.notify.description", json!([{"changeId":"change-id","title":"Decision needed","body":"Choose the deployment window."}]),
            json!({"type":"object","required":["changeId","title","body"],"properties":{
                "changeId":{"type":"string","minLength":1},"title":{"type":"string","minLength":1,"maxLength":200},"body":{"type":"string","minLength":1,"maxLength":8000}},"additionalProperties":false})))
}
fn assistant_work_change_definition() -> ToolCatalogDefinition {
    // Model providers require a concrete object at the parameter root. Operation-
    // specific required fields are enforced by WorkInput before any mutation.
    definition("assistant.work_change", "assistant_work", ToolOperationKind::Command,
        schema("agent.toolCatalog.tools.assistant.work_change.description", json!([{"operation":"list","taskCode":"task-id"}]),
            json!({"type":"object","required":["operation"],"properties":{
                "operation":{"type":"string","enum":["list","recordResult","record","resolve"],"x-i18n-description-key":"agent.toolCatalog.tools.assistant.work_change.params.operation"},
                "taskCode":{"type":"string","minLength":1},
                "result":{"type":"string","minLength":1,"maxLength":32000},
                "changeKey":{"type":"string","minLength":1,"maxLength":200},
                "kind":{"type":"string","enum":["Progress","Completed","NeedsDecision","Blocked"]},
                "summary":{"type":"string","minLength":1,"maxLength":8000},
                "evidence":{"type":"array","minItems":1,"maxItems":20,"items":{"type":"string","minLength":1,"maxLength":2000}},
                "requestedAction":{"type":"string","maxLength":8000},
                "changeId":{"type":"string","minLength":1},
                "resolution":{"type":"string","minLength":1,"maxLength":8000}
            },"additionalProperties":false})))
}

fn assistant_soul_read_definition() -> ToolCatalogDefinition {
    definition("assistant.soul_read", "assistant_identity", ToolOperationKind::Query,
        schema("agent.toolCatalog.tools.assistant.soul_read.description", json!([{}]),json!({"type":"object","properties":{},"additionalProperties":false})))
}
fn assistant_soul_update_definition() -> ToolCatalogDefinition {
    definition("assistant.soul_update", "assistant_identity", ToolOperationKind::Command,
        schema("agent.toolCatalog.tools.assistant.soul_update.description", json!([
            {"name":"__i18n__agent.toolCatalog.tools.assistant.soul_update.example.name"},
            {"edits":[{"old":"","new":"__i18n__agent.toolCatalog.tools.assistant.soul_update.example.soul"}]}
        ]),json!({"type":"object","properties":{
        "name":{"type":"string","minLength":1,"maxLength":100,"x-i18n-description-key":"agent.toolCatalog.tools.assistant.soul_update.params.name"},
        "initialSoul":{"type":"string","minLength":1,"maxLength":16384,"x-i18n-description-key":"agent.toolCatalog.tools.assistant.soul_update.params.initialSoul"},
        "edits":{"type":"array","minItems":1,"x-i18n-description-key":"agent.toolCatalog.tools.assistant.soul_update.params.edits","items":{"type":"object","required":["old","new"],"properties":{
            "old":{"type":"string","maxLength":16384,"x-i18n-description-key":"agent.toolCatalog.tools.assistant.soul_update.params.edits.old"},
            "new":{"type":"string","maxLength":16384,"x-i18n-description-key":"agent.toolCatalog.tools.assistant.soul_update.params.edits.new"}
        },"additionalProperties":false}}},"additionalProperties":false})))
}


fn assistant_notification_page_definition() -> ToolCatalogDefinition {
    definition("assistant.notification_page", "assistant_notification", ToolOperationKind::Query,
        schema("agent.toolCatalog.tools.assistant.notification_page.description", json!([{"current":1,"size":20}]),
            json!({"type":"object","properties":{"current":{"type":"integer","minimum":1,"maximum":1000000},"size":{"type":"integer","minimum":1,"maximum":100},"includeArchived":{"type":"boolean"}},"additionalProperties":false})))
}
fn assistant_notification_get_definition() -> ToolCatalogDefinition {
    definition("assistant.notification_get", "assistant_notification", ToolOperationKind::Query,
        schema("agent.toolCatalog.tools.assistant.notification_get.description", json!([{"notificationId":"work-change:change-id"}]),
            json!({"type":"object","required":["notificationId"],"properties":{"notificationId":{"type":"string","minLength":1}},"additionalProperties":false})))
}

fn assistant_workspace_task_inspect_definition() -> ToolCatalogDefinition {
    definition(
        "assistant.workspace_task_inspect",
        "assistant_work",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.assistant.workspace_task_inspect.description",
            json!([{"taskCode":"TSK-1","historyLimit":12}]),
            json!({
                "type": "object",
                "required": ["taskCode"],
                "properties": {
                    "taskCode": { "type": "string", "minLength": 1 },
                    "historyLimit": { "type": "integer", "minimum": 1, "maximum": 50 }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn assistant_workspace_task_execute_definition() -> ToolCatalogDefinition {
    definition(
        "assistant.workspace_task_execute",
        "assistant_work",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.assistant.workspace_task_execute.description",
            json!([{"taskCode":"TSK-1"}]),
            json!({
                "type": "object",
                "required": ["taskCode"],
                "properties": {
                    "taskCode": { "type": "string", "minLength": 1 }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn assistant_workspace_task_resume_definition() -> ToolCatalogDefinition {
    definition(
        "assistant.workspace_task_resume",
        "assistant_work",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.assistant.workspace_task_resume.description",
            json!([
                {"taskCode":"TSK-1","message":"Continue executing this task and update its status when complete."},
                {"taskCode":"TSK-1","answers":[{"interactionId":"interaction-id","value":{"answer":"Proceed"}}]}
            ]),
            json!({
                "type": "object",
                "required": ["taskCode"],
                "properties": {
                    "taskCode": { "type": "string", "minLength": 1 },
                    "message": { "type": "string", "minLength": 1, "maxLength": 16000 },
                    "answers": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "required": ["interactionId", "value"],
                            "properties": {
                                "interactionId": { "type": "string", "minLength": 1 },
                                "value": {}
                            },
                            "additionalProperties": false
                        }
                    }
                },
                "additionalProperties": false
            }),
        ),
    )
}
fn task_get_definition() -> ToolCatalogDefinition {
    task_code_definition("task.get", ToolOperationKind::Query)
}
