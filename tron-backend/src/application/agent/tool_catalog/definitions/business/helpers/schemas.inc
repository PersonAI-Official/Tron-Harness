pub(super) fn page_properties(extra: Value) -> Value {
    let mut properties = json!({
        "current": { "type": "integer", "minimum": 1, "default": 1, "x-i18n-description-key": "agent.toolCatalog.common.params.current" },
        "size": { "type": "integer", "minimum": 1, "maximum": 100, "default": 50, "x-i18n-description-key": "agent.toolCatalog.common.params.size" }
    });
    if let (Value::Object(target), Value::Object(extra)) = (&mut properties, extra) {
        target.extend(extra);
    }
    properties
}

pub(super) fn workspace_scoped_page_schema(extra: Value) -> Value {
    json!({
        "type": "object",
        "properties": page_properties({
            let mut object = json!({
                "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" }
            });
            if let (Value::Object(target), Value::Object(extra)) = (&mut object, extra) {
                target.extend(extra);
            }
            object
        }),
        "additionalProperties": false
    })
}

pub(super) fn workspace_code_schema(description_key: &'static str, examples: Value) -> Value {
    schema(
        description_key,
        examples,
        json!({
            "type": "object",
            "properties": {
                "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.workspace.get.params.workspaceCode" }
            },
            "additionalProperties": false
        }),
    )
}

pub(super) fn task_code_definition(
    tool_code: &'static str,
    operation_kind: ToolOperationKind,
) -> ToolCatalogDefinition {
    definition(
        tool_code,
        "harness_task",
        operation_kind,
        schema(
            tool_key(tool_code, "description"),
            json!([{ "taskCode": "TSK-1" }]),
            json!({
                "type": "object",
                "required": ["taskCode"],
                "properties": {
                    "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
                    "taskCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.taskCode" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

pub(super) fn task_mutation_schema(create: bool) -> Value {
    let required = if create {
        json!(["title"])
    } else {
        json!(["taskCode"])
    };
    let mut properties = json!({
        "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
        "parentTaskCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.parentTaskCode" },
        "title": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.title" },
        "dueAt": { "type": ["integer", "null"], "minimum": 0, "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.dueAt" },
        "timezone": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.timezone" },
        "description": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.description" },
        "priority": { "type": "string", "enum": ["low", "medium", "high", "extra_high"], "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.priority" },
        "taskType": { "type": "string", "enum": ["general", "feature", "bug"], "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.taskType" },
        "sourceType": { "type": "string", "enum": ["internal", "github", "gitlab"], "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.sourceType" },
        "sourceUrl": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.sourceUrl" },
        "assigneeUserCodes": { "type": "array", "items": { "type": "string" }, "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.assigneeUserCodes" },
        "agentCodes": { "type": "array", "items": { "type": "string" }, "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.agentCodes" }
    });
    if !create {
        let map = properties.as_object_mut().expect("object");
        map.insert(
            "taskCode".into(),
            json!({ "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.taskCode" }),
        );
        map.insert(
            "status".into(),
            json!({ "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.status" }),
        );
        map.insert(
            "progress".into(),
            json!({ "type": "integer", "minimum": 0, "maximum": 100, "x-i18n-description-key": "agent.toolCatalog.tools.task.common.params.progress" }),
        );
    }
    json!({
        "type": "object",
        "required": required,
        "properties": properties,
        "additionalProperties": false
    })
}

pub(super) fn variable_mutation_schema(create: bool) -> Value {
    let required = if create {
        json!(["key", "value"])
    } else {
        json!(["key"])
    };
    json!({
        "type": "object",
        "required": required,
        "properties": {
            "workspaceCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.workspaceCode" },
            "key": { "type": "string", "minLength": 1, "x-i18n-description-key": "agent.toolCatalog.tools.variable.common.params.key" },
            "value": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.variable.common.params.value" },
            "description": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.common.params.description" },
            "isSensitive": { "type": "boolean", "x-i18n-description-key": "agent.toolCatalog.tools.variable.common.params.isSensitive" },
            "valueMode": { "type": "string", "enum": ["replace", "preserve"], "x-i18n-description-key": "agent.toolCatalog.tools.variable.common.params.valueMode" }
        },
        "additionalProperties": false
    })
}
