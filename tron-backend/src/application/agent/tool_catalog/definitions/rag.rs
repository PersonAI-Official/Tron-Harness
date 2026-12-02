use super::{ToolCatalogDefinition, schema};
use crate::domain::agent::{ToolAvailabilityState, ToolOperationKind};
use serde_json::json;
pub(super) fn tool_definitions() -> Vec<ToolCatalogDefinition> {
    vec![
        ToolCatalogDefinition {
            tool_code: "rag.search",
            tool_name: "rag_search".into(),
            domain_code: "harness_rag",
            category_code: "tron.platform",
            name_i18n_key: "agent.toolCatalog.tools.rag.search.name",
            description_i18n_key: "agent.toolCatalog.tools.rag.search.description",
            operation_kind: ToolOperationKind::Query,
            input_schema: schema(
                "agent.toolCatalog.tools.rag.search.description",
                json!([{"query":"__i18n__agent.toolCatalog.tools.rag.search.example.query"}]),
                json!({"type":"object","required":["query"],"properties":{"query":{"type":"string","minLength":1},"corpusIds":{"type":"array","items":{"type":"string"}},"filters":{"type":"object"},"limit":{"type":"integer","minimum":1,"maximum":100,"default":8}},"additionalProperties":false}),
            ),
            module_owner: "rag",
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary_i18n_key: "agent.toolCatalog.tools.rag.search.summary",
        },
        ToolCatalogDefinition {
            tool_code: "rag.read_image",
            tool_name: "rag_read_image".into(),
            domain_code: "harness_rag",
            category_code: "tron.platform",
            name_i18n_key: "agent.toolCatalog.tools.rag.read_image.name",
            description_i18n_key: "agent.toolCatalog.tools.rag.read_image.description",
            operation_kind: ToolOperationKind::Query,
            input_schema: schema(
                "agent.toolCatalog.tools.rag.read_image.description",
                json!([{"resourceCode":"__i18n__agent.toolCatalog.tools.rag.read_image.example.resourceCode"}]),
                json!({"type":"object","required":["resourceCode"],"properties":{"resourceCode":{"type":"string","minLength":1}},"additionalProperties":false}),
            ),
            module_owner: "rag",
            availability_state: ToolAvailabilityState::Available,
            sample_result_summary_i18n_key: "agent.toolCatalog.tools.rag.read_image.summary",
        },
    ]
}
