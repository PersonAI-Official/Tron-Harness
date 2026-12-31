use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    application::assistant::{AssistantService, NotificationPageQuery, NotificationPageStatus},
    domain::{
        agent::{AgentRunContext, Tool, ToolError, ToolExecutionResult, ToolRequest},
        assistant::PlatformNotification,
    },
};

use super::common::{
    PagedToolRecords, json_observation, optional_trimmed, parse_tool_input, service_tool_error,
};

pub(super) fn tools(assistants: AssistantService) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(PlatformNotificationPageTool {
            assistants: assistants.clone(),
        }),
        Arc::new(PlatformNotificationGetTool {
            assistants: assistants.clone(),
        }),
        Arc::new(PlatformNotificationUpdateTool {
            assistants: assistants.clone(),
        }),
        Arc::new(PlatformNotificationDeleteTool {
            assistants: assistants.clone(),
        }),
        Arc::new(PlatformNotificationDeleteArchivedTool { assistants }),
    ]
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct NotificationRecord {
    id: String,
    assistant_code: Option<String>,
    title: String,
    body: String,
    category: String,
    target: Value,
    read_at: Option<i64>,
    resolved_at: Option<i64>,
    archived_at: Option<i64>,
    created_at: i64,
}

impl From<PlatformNotification> for NotificationRecord {
    fn from(n: PlatformNotification) -> Self {
        Self {
            id: n.id,
            assistant_code: n.assistant_code,
            title: n.title,
            body: n.body,
            category: n.category,
            target: n.target,
            read_at: n.read_at,
            resolved_at: n.resolved_at,
            archived_at: n.archived_at,
            created_at: n.created_at,
        }
    }
}

fn require_notification_id(raw: String) -> Result<String, ToolError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ToolError::ExecutionFailed(
            "notificationId is required.".into(),
        ));
    }
    Ok(trimmed.to_string())
}

fn require_notification_ids(raw: Vec<String>) -> Result<Vec<String>, ToolError> {
    let ids: Vec<String> = raw.into_iter().map(|id| id.trim().to_string()).collect();
    if ids.is_empty() || ids.len() > 500 || ids.iter().any(|id| id.is_empty() || id.len() > 128) {
        return Err(ToolError::ExecutionFailed(
            "ids must contain 1 to 500 non-empty notification IDs (max length 128).".into(),
        ));
    }
    Ok(ids)
}

#[derive(Clone)]
struct PlatformNotificationPageTool {
    assistants: AssistantService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
enum PageStatusInput {
    All,
    Unread,
    Read,
    Archived,
}

impl From<PageStatusInput> for NotificationPageStatus {
    fn from(value: PageStatusInput) -> Self {
        match value {
            PageStatusInput::All => Self::All,
            PageStatusInput::Unread => Self::Unread,
            PageStatusInput::Read => Self::Read,
            PageStatusInput::Archived => Self::Archived,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlatformNotificationPageInput {
    current: Option<usize>,
    size: Option<usize>,
    search: Option<String>,
    status: Option<PageStatusInput>,
    category: Option<String>,
    assistant_code: Option<String>,
    resolved: Option<bool>,
    #[serde(default)]
    include_archived: bool,
}

impl Tool for PlatformNotificationPageTool {
    fn name(&self) -> &str {
        "platform_notification_page"
    }

    fn exec(
        &self,
        request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: PlatformNotificationPageInput = parse_tool_input(request.input)?;
        let current = input.current.unwrap_or(1).max(1);
        let size = input.size.unwrap_or(20).clamp(1, 100);
        let (total, records) = self
            .assistants
            .page_notifications(NotificationPageQuery {
                current,
                size,
                search: optional_trimmed(input.search),
                status: input.status.map(Into::into),
                category: optional_trimmed(input.category),
                assistant_code: optional_trimmed(input.assistant_code),
                resolved: input.resolved,
                include_archived: input.include_archived,
            })
            .map_err(service_tool_error)?;
        let output = PagedToolRecords {
            current,
            size,
            total,
            records: records.into_iter().map(NotificationRecord::from).collect(),
        };
        json_observation(self.name(), &output)
    }
}

#[derive(Clone)]
struct PlatformNotificationGetTool {
    assistants: AssistantService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlatformNotificationIdInput {
    notification_id: String,
}

impl Tool for PlatformNotificationGetTool {
    fn name(&self) -> &str {
        "platform_notification_get"
    }

    fn exec(
        &self,
        request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: PlatformNotificationIdInput = parse_tool_input(request.input)?;
        let id = require_notification_id(input.notification_id)?;
        let record = self
            .assistants
            .notification(&id)
            .map_err(service_tool_error)?
            .map(NotificationRecord::from)
            .ok_or_else(|| {
                ToolError::ExecutionFailed(format!("Notification `{id}` not found."))
            })?;
        json_observation(self.name(), &record)
    }
}

#[derive(Clone)]
struct PlatformNotificationUpdateTool {
    assistants: AssistantService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlatformNotificationUpdateInput {
    ids: Vec<String>,
    read: Option<bool>,
    archived: Option<bool>,
}

impl Tool for PlatformNotificationUpdateTool {
    fn name(&self) -> &str {
        "platform_notification_update"
    }

    fn exec(
        &self,
        request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: PlatformNotificationUpdateInput = parse_tool_input(request.input)?;
        let ids = require_notification_ids(input.ids)?;
        if input.read.is_none() && input.archived.is_none() {
            return Err(ToolError::ExecutionFailed(
                "At least one of read or archived is required.".into(),
            ));
        }
        let updated_count = self
            .assistants
            .set_notifications_state(ids, input.read, input.archived)
            .map_err(service_tool_error)?;
        json_observation(
            self.name(),
            &json!({
                "updatedCount": updated_count,
            }),
        )
    }
}

#[derive(Clone)]
struct PlatformNotificationDeleteTool {
    assistants: AssistantService,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PlatformNotificationDeleteInput {
    ids: Vec<String>,
}

impl Tool for PlatformNotificationDeleteTool {
    fn name(&self) -> &str {
        "platform_notification_delete"
    }

    fn exec(
        &self,
        request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let input: PlatformNotificationDeleteInput = parse_tool_input(request.input)?;
        let ids = require_notification_ids(input.ids)?;
        let deleted_count = self
            .assistants
            .delete_notifications(ids)
            .map_err(service_tool_error)?;
        json_observation(
            self.name(),
            &json!({
                "deletedCount": deleted_count,
            }),
        )
    }
}

#[derive(Clone)]
struct PlatformNotificationDeleteArchivedTool {
    assistants: AssistantService,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyInput {}

impl Tool for PlatformNotificationDeleteArchivedTool {
    fn name(&self) -> &str {
        "platform_notification_delete_archived"
    }

    fn exec(
        &self,
        request: ToolRequest,
        _context: &AgentRunContext,
    ) -> Result<ToolExecutionResult, ToolError> {
        let _: EmptyInput = parse_tool_input(request.input)?;
        let deleted_count = self
            .assistants
            .delete_archived_notifications()
            .map_err(service_tool_error)?;
        json_observation(
            self.name(),
            &json!({
                "deletedCount": deleted_count,
            }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        application::agent::{BusinessToolCatalog, assistant_workspace_tool},
        domain::agent::ToolOperationKind,
    };

    #[test]
    fn catalog_exposes_harness_notification_domain_and_tools() {
        let domains = BusinessToolCatalog::domains("en-US");
        let domain = domains
            .iter()
            .find(|item| item.domain_code == "harness_notification")
            .expect("harness_notification domain should exist");
        assert_eq!(domain.tool_count, 5);
        assert!(domain.has_mutation_tools);
        assert!(!domain.name.is_empty());
        assert!(!domain.description.is_empty());
        assert!(!domain.name.starts_with("agent.toolCatalog."));
        assert!(!domain.description.starts_with("agent.toolCatalog."));
        assert!(BusinessToolCatalog::tool("platform.notification.batch_update", "en-US").is_none());

        let expected = [
            (
                "platform.notification.page",
                "platform_notification_page",
                ToolOperationKind::Query,
            ),
            (
                "platform.notification.get",
                "platform_notification_get",
                ToolOperationKind::Query,
            ),
            (
                "platform.notification.update",
                "platform_notification_update",
                ToolOperationKind::Command,
            ),
            (
                "platform.notification.delete",
                "platform_notification_delete",
                ToolOperationKind::Command,
            ),
            (
                "platform.notification.delete_archived",
                "platform_notification_delete_archived",
                ToolOperationKind::Command,
            ),
        ];

        for (code, name, kind) in expected {
            let record = BusinessToolCatalog::tool(code, "en-US")
                .unwrap_or_else(|| panic!("missing tool {code}"));
            assert_eq!(record.tool_name, name);
            assert_eq!(record.domain_code, "harness_notification");
            assert_eq!(record.operation_kind, kind);
            assert!(BusinessToolCatalog::is_platform_tool(&record));
            assert!(assistant_workspace_tool(&record));
            assert!(!record.name.starts_with("agent.toolCatalog."));
            assert!(!record.description.starts_with("agent.toolCatalog."));
            assert!(!record.sample_result_summary.starts_with("agent.toolCatalog."));
            assert_ne!(record.name, "Unknown");
            let schema_text = record.input_schema.to_string();
            assert!(
                !schema_text.contains("x-i18n-description-key"),
                "{code} schema still has unresolved i18n keys: {schema_text}"
            );
            assert!(
                !schema_text.contains("agent.toolCatalog."),
                "{code} schema still contains raw key: {schema_text}"
            );
        }
    }

    #[test]
    fn notification_tool_input_validation_rejects_invalid_payloads() {
        assert!(require_notification_id("   ".into()).is_err());
        assert_eq!(
            require_notification_id("  n-1  ".into()).expect("valid id"),
            "n-1"
        );
        assert!(require_notification_ids(vec![]).is_err());
        assert!(require_notification_ids(vec!["  ".into()]).is_err());
        assert!(require_notification_ids(vec!["n-1".into(); 501]).is_err());
        assert_eq!(
            require_notification_ids(vec![" n-1 ".into()]).expect("valid ids"),
            vec!["n-1"]
        );
        assert!(
            serde_json::from_value::<PlatformNotificationPageInput>(json!({
                "status": "invalid"
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<PlatformNotificationPageInput>(json!({
                "status": "unread",
                "category": "mcp",
                "resolved": false,
                "includeArchived": true
            }))
            .is_ok()
        );
        assert!(
            serde_json::from_value::<PlatformNotificationUpdateInput>(json!({
                "ids": ["n-1"],
                "read": false,
                "archived": false
            }))
            .is_ok()
        );
        assert!(
            serde_json::from_value::<PlatformNotificationDeleteInput>(json!({
                "ids": ["n-1", "n-2"]
            }))
            .is_ok()
        );
        assert!(
            serde_json::from_value::<EmptyInput>(json!({ "unexpected": true })).is_err()
        );
    }
}
