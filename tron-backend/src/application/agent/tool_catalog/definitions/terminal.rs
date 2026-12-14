use super::{ToolCatalogDefinition, coding::official_schema};
use crate::domain::agent::{ToolAvailabilityState, ToolOperationKind};
use serde_json::{Value, json};
pub(super) fn tool_definitions() -> Vec<ToolCatalogDefinition> {
    vec![
        ToolCatalogDefinition {
            tool_code: "terminal.start",
            tool_name: "terminal_start".into(),
            domain_code: "terminal",
            category_code: "system.command",
            name_i18n_key: "",
            description_i18n_key: "",
            operation_kind: ToolOperationKind::Command,
            input_schema: terminal_schema("terminal_start"),
            module_owner: "coding",
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary_i18n_key: "",
        },
        ToolCatalogDefinition {
            tool_code: "terminal.read",
            tool_name: "terminal_read".into(),
            domain_code: "terminal",
            category_code: "system.command",
            name_i18n_key: "",
            description_i18n_key: "",
            operation_kind: ToolOperationKind::Command,
            input_schema: terminal_schema("terminal_read"),
            module_owner: "coding",
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary_i18n_key: "",
        },
        ToolCatalogDefinition {
            tool_code: "terminal.write",
            tool_name: "terminal_write".into(),
            domain_code: "terminal",
            category_code: "system.command",
            name_i18n_key: "",
            description_i18n_key: "",
            operation_kind: ToolOperationKind::Command,
            input_schema: terminal_schema("terminal_write"),
            module_owner: "coding",
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary_i18n_key: "",
        },
        ToolCatalogDefinition {
            tool_code: "terminal.stop",
            tool_name: "terminal_stop".into(),
            domain_code: "terminal",
            category_code: "system.command",
            name_i18n_key: "",
            description_i18n_key: "",
            operation_kind: ToolOperationKind::Command,
            input_schema: terminal_schema("terminal_stop"),
            module_owner: "coding",
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary_i18n_key: "",
        },
        ToolCatalogDefinition {
            tool_code: "terminal.list",
            tool_name: "terminal_list".into(),
            domain_code: "terminal",
            category_code: "system.command",
            name_i18n_key: "",
            description_i18n_key: "",
            operation_kind: ToolOperationKind::Command,
            input_schema: terminal_schema("terminal_list"),
            module_owner: "coding",
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary_i18n_key: "",
        },
    ]
}

// Display metadata and validation rules come from the official local tool catalog.
fn terminal_schema(name: &str) -> Value {
    let mut definition = official_schema(name);
    if name == "terminal_start"
        && let Value::Object(map) = &mut definition
    {
        map.insert(
            "examples".to_string(),
            json!([{"command":"npm run dev","cwd":"front"},{"interactive":true,"cwd":"front"}]),
        );
    }
    definition
}
