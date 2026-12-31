fn platform_prompt_page_definition() -> ToolCatalogDefinition {
    definition(
        "platform.prompt.page",
        "harness_prompt",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.platform.prompt.page.description",
            json!([{ "current": 1, "size": 20, "search": "release", "enabled": true }]),
            json!({
                "type": "object",
                "properties": {
                    "current": { "type": "integer", "minimum": 1, "default": 1 },
                    "size": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 },
                    "search": { "type": "string" },
                    "category": { "type": "string", "enum": ["SYSTEM", "PERSONA", "AGENT_ROLE", "TOOL", "TEMPLATE", "ACTION"] },
                    "enabled": { "type": "boolean" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn platform_prompt_get_definition() -> ToolCatalogDefinition {
    platform_code_definition(
        "platform.prompt.get",
        "harness_prompt",
        "promptCode",
        "PROMPT-1",
        ToolOperationKind::Query,
    )
}

fn platform_prompt_create_definition() -> ToolCatalogDefinition {
    definition(
        "platform.prompt.create",
        "harness_prompt",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.platform.prompt.create.description",
            json!([
                { "displayName": "Release summary", "category": "TEMPLATE", "promptBody": "Summarize {{release}}", "enabled": true, "variables": [{ "name": "release", "type": "STRING", "description": "Release name", "sourceKind": "MANAGED", "managedVariableKey": "RELEASE_NAME" }] },
                { "displayName": "User message summary", "category": "ACTION", "promptBody": "Summarize: {{user_message}}", "enabled": true, "variables": [{ "name": "user_message", "type": "STRING", "description": "The user's message", "sourceKind": "RUNTIME", "runtimeProvider": "CHAT_USER_MESSAGE" }] }
            ]),
            platform_prompt_mutation_schema(true),
        ),
    )
}

fn platform_prompt_update_definition() -> ToolCatalogDefinition {
    definition(
        "platform.prompt.update",
        "harness_prompt",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.platform.prompt.update.description",
            json!([{ "promptCode": "PROMPT-1", "expectedVersion": 1, "displayName": "Release summary", "promptBody": "Summarize {{release}}", "enabled": true, "variables": [] }]),
            platform_prompt_mutation_schema(false),
        ),
    )
}

fn platform_prompt_delete_definition() -> ToolCatalogDefinition {
    platform_code_definition(
        "platform.prompt.delete",
        "harness_prompt",
        "promptCode",
        "PROMPT-1",
        ToolOperationKind::Command,
    )
}

fn platform_prompt_mutation_schema(create: bool) -> serde_json::Value {
    let mut properties = json!({
        "displayName": { "type": "string", "minLength": 1 },
        "category": { "type": "string", "enum": ["SYSTEM", "PERSONA", "AGENT_ROLE", "TOOL", "TEMPLATE", "ACTION"] },
        "promptBody": { "type": "string" },
        "description": { "type": "string" },
        "enabled": { "type": "boolean", "default": true },
        "variables": {
            "type": "array",
            "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.description",
            "items": platform_prompt_variable_schema()
        }
    });
    let required = if create {
        json!(["displayName", "category", "promptBody", "variables"])
    } else {
        json!([
            "promptCode",
            "expectedVersion",
            "displayName",
            "promptBody",
            "variables"
        ])
    };
    if !create {
        properties
            .as_object_mut()
            .expect("prompt schema properties")
            .remove("category");
        properties["promptCode"] = json!({ "type": "string", "minLength": 1 });
        properties["expectedVersion"] = json!({ "type": "integer", "minimum": 1 });
    }
    json!({ "type": "object", "required": required, "properties": properties, "additionalProperties": false })
}

fn platform_prompt_variable_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.item",
        "required": ["name", "type", "description", "sourceKind"],
        "properties": {
            "name": { "type": "string", "minLength": 1, "maxLength": 64, "pattern": "^[A-Za-z_][A-Za-z0-9_]*$", "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.name" },
            "type": { "type": "string", "enum": ["STRING", "NUMBER", "BOOLEAN", "JSON"], "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.type" },
            "description": { "type": "string", "minLength": 1, "maxLength": 200, "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.descriptionText" },
            "sourceKind": { "type": "string", "enum": ["MANAGED", "RUNTIME"], "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.sourceKind" },
            "managedVariableKey": { "type": "string", "minLength": 1, "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.managedVariableKey" },
            "runtimeProvider": { "type": "string", "enum": ["CHAT_USER_MESSAGE", "TERMINAL_USER_REQUEST", "TASK_CONTEXT"], "x-i18n-description-key": "agent.toolCatalog.tools.platform.prompt.variables.runtimeProvider" }
        },
        // Keep to the schema keywords already used by tool definitions
        // (oneOf/not) so every model protocol accepts the contract.
        // The three RUNTIME branches mirror the variables registered by
        // builtin prompts; keep them in sync with builtin-prompts.json.
        "oneOf": [
            {
                "properties": { "sourceKind": { "const": "MANAGED" } },
                "required": ["managedVariableKey"],
                "not": { "required": ["runtimeProvider"] }
            },
            {
                "properties": { "sourceKind": { "const": "RUNTIME" } },
                "required": ["runtimeProvider"],
                "not": { "required": ["managedVariableKey"] },
                "oneOf": [
                    { "properties": { "name": { "const": "user_message" }, "type": { "const": "STRING" }, "runtimeProvider": { "const": "CHAT_USER_MESSAGE" } } },
                    { "properties": { "name": { "const": "user_request" }, "type": { "const": "STRING" }, "runtimeProvider": { "const": "TERMINAL_USER_REQUEST" } } },
                    { "properties": { "name": { "const": "task_context" }, "type": { "const": "STRING" }, "runtimeProvider": { "const": "TASK_CONTEXT" } } }
                ]
            }
        ],
        "additionalProperties": false
    })
}

fn platform_mcp_page_definition() -> ToolCatalogDefinition {
    definition(
        "platform.mcp.page",
        "harness_mcp",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.platform.mcp.page.description",
            json!([{ "current": 1, "size": 20, "search": "github" }]),
            json!({ "type": "object", "properties": { "current": { "type": "integer", "minimum": 1 }, "size": { "type": "integer", "minimum": 1, "maximum": 100 }, "search": { "type": "string" } }, "additionalProperties": false }),
        ),
    )
}

fn platform_mcp_get_definition() -> ToolCatalogDefinition {
    platform_code_definition(
        "platform.mcp.get",
        "harness_mcp",
        "serverCode",
        "MCP-1",
        ToolOperationKind::Query,
    )
}

fn platform_mcp_create_definition() -> ToolCatalogDefinition {
    definition(
        "platform.mcp.create",
        "harness_mcp",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.platform.mcp.create.description",
            json!([{ "serverCode": "github", "name": "GitHub MCP", "transportKind": "streamable_http", "url": "https://mcp.example.com", "authKind": "none" }]),
            platform_mcp_mutation_schema(),
        ),
    )
}

fn platform_mcp_update_definition() -> ToolCatalogDefinition {
    definition(
        "platform.mcp.update",
        "harness_mcp",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.platform.mcp.update.description",
            json!([{ "serverCode": "github", "name": "GitHub MCP", "transportKind": "streamable_http", "url": "https://mcp.example.com", "authKind": "none" }]),
            platform_mcp_mutation_schema(),
        ),
    )
}

fn platform_mcp_delete_definition() -> ToolCatalogDefinition {
    platform_code_definition(
        "platform.mcp.delete",
        "harness_mcp",
        "serverCode",
        "github",
        ToolOperationKind::Command,
    )
}

fn platform_mcp_mutation_schema() -> serde_json::Value {
    json!({
        "type": "object", "required": ["serverCode", "name", "transportKind"],
        "properties": {
            "serverCode": { "type": "string", "minLength": 1 }, "name": { "type": "string", "minLength": 1 }, "description": { "type": "string" },
            "transportKind": { "type": "string", "enum": ["streamable_http", "stdio"] }, "url": { "type": "string" },
            "authKind": { "type": "string", "enum": ["none", "bearer_static"] }, "authPayload": { "type": "object" },
            "headers": { "type": "object", "additionalProperties": { "type": "string" } }, "headersVariableRefs": { "type": "object", "additionalProperties": { "type": "string" } },
            "command": { "type": "string" }, "args": { "type": "array", "items": { "type": "string" } },
            "envVariableRefs": { "type": "object", "additionalProperties": { "type": "string" } }, "envPassthroughRefs": { "type": "array", "items": { "type": "string" } }, "workingDirectory": { "type": "string" }
        }, "additionalProperties": false
    })
}

fn platform_notification_page_definition() -> ToolCatalogDefinition {
    definition(
        "platform.notification.page",
        "harness_notification",
        ToolOperationKind::Query,
        schema(
            "agent.toolCatalog.tools.platform.notification.page.description",
            json!([{ "current": 1, "size": 20, "status": "unread" }]),
            json!({
                "type": "object",
                "properties": {
                    "current": { "type": "integer", "minimum": 1, "default": 1, "x-i18n-description-key": "agent.toolCatalog.common.params.current" },
                    "size": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20, "x-i18n-description-key": "agent.toolCatalog.common.params.size" },
                    "search": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.page.params.search" },
                    "status": { "type": "string", "enum": ["all", "unread", "read", "archived"], "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.page.params.status" },
                    "category": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.page.params.category" },
                    "assistantCode": { "type": "string", "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.page.params.assistantCode" },
                    "resolved": { "type": "boolean", "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.page.params.resolved" },
                    "includeArchived": { "type": "boolean", "default": false, "x-i18n-description-key": "agent.toolCatalog.common.params.includeArchived" }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn platform_notification_get_definition() -> ToolCatalogDefinition {
    platform_code_definition(
        "platform.notification.get",
        "harness_notification",
        "notificationId",
        "NOTIF-1",
        ToolOperationKind::Query,
    )
}

fn platform_notification_update_definition() -> ToolCatalogDefinition {
    definition(
        "platform.notification.update",
        "harness_notification",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.platform.notification.update.description",
            json!([
                { "ids": ["NOTIF-1"], "read": true },
                { "ids": ["NOTIF-1", "NOTIF-2"], "archived": true }
            ]),
            json!({
                "type": "object",
                "required": ["ids"],
                "properties": {
                    "ids": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 500,
                        "items": { "type": "string", "minLength": 1 },
                        "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.common.params.ids"
                    },
                    "read": { "type": "boolean", "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.update.params.read" },
                    "archived": { "type": "boolean", "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.update.params.archived" }
                },
                "anyOf": [
                    { "required": ["read"] },
                    { "required": ["archived"] }
                ],
                "additionalProperties": false
            }),
        ),
    )
}

fn platform_notification_delete_definition() -> ToolCatalogDefinition {
    definition(
        "platform.notification.delete",
        "harness_notification",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.platform.notification.delete.description",
            json!([{ "ids": ["NOTIF-1", "NOTIF-2"] }]),
            json!({
                "type": "object",
                "required": ["ids"],
                "properties": {
                    "ids": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 500,
                        "items": { "type": "string", "minLength": 1 },
                        "x-i18n-description-key": "agent.toolCatalog.tools.platform.notification.common.params.ids"
                    }
                },
                "additionalProperties": false
            }),
        ),
    )
}

fn platform_notification_delete_archived_definition() -> ToolCatalogDefinition {
    definition(
        "platform.notification.delete_archived",
        "harness_notification",
        ToolOperationKind::Command,
        schema(
            "agent.toolCatalog.tools.platform.notification.delete_archived.description",
            json!([{}]),
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
    )
}
