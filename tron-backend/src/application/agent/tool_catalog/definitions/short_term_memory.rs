use super::{ToolCatalogDefinition, schema};
use crate::domain::agent::{ToolAvailabilityState, ToolOperationKind};
use serde_json::json;

pub(super) fn tool_definitions() -> Vec<ToolCatalogDefinition> {
    vec![ToolCatalogDefinition {
        tool_code: "todo.update",
        tool_name: "todo_update".into(),
        domain_code: "harness_memory",
        category_code: "tron.platform",
        name_i18n_key: "agent.toolCatalog.tools.todo.update.name",
        description_i18n_key: "agent.toolCatalog.tools.todo.update.description",
        operation_kind: ToolOperationKind::Command,
        input_schema: schema(
            "agent.toolCatalog.tools.todo.update.description",
            json!([{ "todos": [{ "content": "Inspect transcript storage", "status": "in_progress" }, { "content": "Update response format", "status": "pending" }] }]),
            json!({
                "type": "object",
                "required": ["todos"],
                "properties": {
                    "todos": {
                        "type": "array",
                        "maxItems": 50,
                        "items": {
                            "type": "object",
                            "required": ["content", "status"],
                            "properties": {
                                "content": { "type": "string", "minLength": 1, "maxLength": 500, "x-i18n-description-key": "agent.toolCatalog.tools.todo.update.params.content" },
                                "status": { "type": "string", "enum": ["pending", "in_progress", "completed"], "x-i18n-description-key": "agent.toolCatalog.tools.todo.update.params.status" }
                            },
                            "additionalProperties": false
                        }
                    }
                },
                "additionalProperties": false
            }),
        ),
        module_owner: "short-term-memory",
        availability_state: ToolAvailabilityState::Available,
        sample_result_summary_i18n_key: "agent.toolCatalog.tools.todo.update.sampleResultSummary",
    }]
}
