//! Session Plan: persist the single plan document owned by one chat session.
//!
//! The pack contributes one tool (`save_plan`), the trusted run options that
//! carry the session identity and the host-owned store, and the public custom
//! event announcing a successful save. It never touches the filesystem, the
//! database or the project workspace itself: the host implements
//! [`SessionPlanStore`] and owns path resolution, atomic writes and metadata
//! persistence.
//!
//! The tool is leased only when the host inserts [`SessionPlanRunOptions`] for
//! the run (plan mode, root session runs only). It writes the session plan
//! document under the session directory, which keeps plan mode read-only for
//! the project workspace.

use std::sync::Arc;

use async_trait::async_trait;
use eliteforge_agent_core::{
    AgentError, CapabilityPackBuilder, OutputEvent, RunContext, Tool, ToolBinding,
    ToolCatalogEntry, ToolCategory, ToolDescriptor, ToolError, ToolLease, ToolOperationKind,
    ToolOutput, ToolProvider, ToolProviderPlugin,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Stable capability pack identity.
pub const PACK_ID: &str = "tron.session-plan";
/// Framework tool identity.
pub const TOOL_ID: &str = "session.plan.save";
/// Model-visible function name.
pub const TOOL_CALL_NAME: &str = "save_plan";
/// CUSTOM event carrying the public saved-plan notice.
pub const EVENT_NAME: &str = "agent.session_plan";
/// Protocol version of the public payload.
pub const VERSION: &str = "v1";
/// Default maximum size of one plan document in UTF-8 bytes (256 KiB).
pub const DEFAULT_MAX_PLAN_BYTES: usize = 256 * 1024;
/// Maximum number of characters accepted for the plan title.
pub const MAX_TITLE_CHARS: usize = 200;
/// Maximum number of characters accepted for the plan summary.
pub const MAX_SUMMARY_CHARS: usize = 500;

/// Tunables applied when the pack is constructed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionPlanConfig {
    /// Maximum size of the Markdown plan body in UTF-8 bytes.
    pub max_plan_bytes: usize,
}

impl Default for SessionPlanConfig {
    fn default() -> Self {
        Self {
            max_plan_bytes: DEFAULT_MAX_PLAN_BYTES,
        }
    }
}

/// Public item shared by the custom event and the tool result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSessionPlanNotice {
    pub plan_id: String,
    pub session_code: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Always `"DRAFT"`: saving a plan (re)opens it for user review.
    pub status: String,
    pub revision: i64,
    pub byte_size: u64,
    pub updated_at: String,
}

/// Host-owned persistence callback for the session plan document and its
/// metadata. Implementations validate nothing here beyond their own storage
/// rules: the tool has already validated the arguments.
#[async_trait]
pub trait SessionPlanStore: Send + Sync {
    async fn save_plan(
        &self,
        session_code: &str,
        run_code: &str,
        title: String,
        summary: Option<String>,
        content: String,
    ) -> Result<SavedSessionPlanNotice, String>;
}

/// Trusted per-run state inserted by the host into `RunRequest.extensions`.
///
/// Its presence is the lease gate: without it the provider leases no tool at
/// all. The host inserts it only for plan-mode runs of a root chat session.
#[derive(Clone)]
pub struct SessionPlanRunOptions {
    pub session_code: String,
    pub store: Arc<dyn SessionPlanStore>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SavePlanArguments {
    #[serde(default)]
    title: String,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    content: String,
}

/// Validated and normalized plan input forwarded to the store.
struct ValidatedPlan {
    title: String,
    summary: Option<String>,
    content: String,
}

fn validate_plan(arguments: Value, max_plan_bytes: usize) -> Result<ValidatedPlan, ToolError> {
    let parsed: SavePlanArguments = serde_json::from_value(arguments)
        .map_err(|error| ToolError::Failed(format!("invalid arguments: {error}")))?;
    let title = parsed.title.trim();
    if title.is_empty() {
        return Err(ToolError::Failed(
            "`title` is required and must not be blank".into(),
        ));
    }
    if title.chars().count() > MAX_TITLE_CHARS {
        return Err(ToolError::Failed(format!(
            "`title` must be at most {MAX_TITLE_CHARS} characters"
        )));
    }
    let summary = parsed
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(summary) = summary
        && summary.chars().count() > MAX_SUMMARY_CHARS
    {
        return Err(ToolError::Failed(format!(
            "`summary` must be at most {MAX_SUMMARY_CHARS} characters"
        )));
    }
    let content = parsed.content.trim();
    if content.is_empty() {
        return Err(ToolError::Failed(
            "`content` is required and must not be blank".into(),
        ));
    }
    if content.len() > max_plan_bytes {
        return Err(ToolError::Failed(format!(
            "`content` must be at most {max_plan_bytes} UTF-8 bytes (received {})",
            content.len()
        )));
    }
    Ok(ValidatedPlan {
        title: title.to_owned(),
        summary: summary.map(str::to_owned),
        content: content.to_owned(),
    })
}

fn descriptor(max_plan_bytes: usize) -> ToolDescriptor {
    ToolDescriptor::new(
        TOOL_ID,
        TOOL_CALL_NAME,
        "Save the complete session plan to the session's `.tron/plan.md` document. \
         This is the only persisted write allowed in plan mode: it stores the plan for \
         this chat session, never in the project workspace. Call it once the plan is \
         ready and again with the full revised document after user feedback. Pass a \
         concise title, a short summary for the plan review card, and the full Markdown \
         content. Do not repeat the whole plan in your chat reply afterwards.",
        json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["title", "summary", "content"],
            "properties": {
                "title": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_TITLE_CHARS,
                    "pattern": "\\S",
                    "description": "Concise plan title shown on the plan review card (trimmed, non-empty, at most 200 characters)."
                },
                "summary": {
                    "type": "string",
                    "minLength": 1,
                    "maxLength": MAX_SUMMARY_CHARS,
                    "pattern": "\\S",
                    "description": "Concise plain-text summary shown on the plan review card (trimmed, at most 500 characters). Required; if omitted, the host derives a fallback from the plan content."
                },
                "content": {
                    "type": "string",
                    "minLength": 1,
                    "pattern": "\\S",
                    "description": format!("Complete Markdown plan document. Must be non-empty and at most {max_plan_bytes} UTF-8 bytes.")
                }
            }
        }),
    )
    // `save_plan` takes one plan document per call; expose its atomic schema
    // directly instead of the framework's batch `items` wrapper so the model
    // can call it with { title, summary, content }.
    .with_operation_kind(ToolOperationKind::Command)
    .with_single_input()
}

/// Catalog category shown by the host tool settings page. Every leased tool
/// must declare one; the catalog rejects uncategorized bindings.
pub fn tool_category() -> ToolCategory {
    ToolCategory::named("tron.platform", "Platform tools")
}

/// Tool provider registered by the pack.
#[derive(Clone)]
pub struct SessionPlanToolProvider {
    config: Arc<SessionPlanConfig>,
}

impl SessionPlanToolProvider {
    pub fn new(config: Arc<SessionPlanConfig>) -> Self {
        Self { config }
    }
}

#[async_trait]
impl ToolProvider for SessionPlanToolProvider {
    fn descriptors(&self) -> Option<Vec<ToolDescriptor>> {
        Some(vec![descriptor(self.config.max_plan_bytes)])
    }

    fn catalog_metadata(&self) -> Option<Vec<ToolCatalogEntry>> {
        Some(vec![ToolCatalogEntry {
            descriptor: descriptor(self.config.max_plan_bytes),
            domain_code: Some("harness_plan".into()),
            category: Some(tool_category()),
        }])
    }

    async fn lease(&self, run: &RunContext) -> Result<ToolLease, AgentError> {
        if run.extensions.get::<SessionPlanRunOptions>().is_none() {
            return Ok(ToolLease::new(vec![]));
        }
        Ok(ToolLease::new(vec![
            ToolBinding::new(
                descriptor(self.config.max_plan_bytes),
                SavePlanTool {
                    config: self.config.clone(),
                },
            )
            .with_domain_code("harness_plan")
            .with_category(tool_category()),
        ]))
    }
}

/// The single `save_plan` tool implementation.
pub struct SavePlanTool {
    config: Arc<SessionPlanConfig>,
}

impl SavePlanTool {
    pub fn new(config: Arc<SessionPlanConfig>) -> Self {
        Self { config }
    }
}

#[async_trait]
impl Tool for SavePlanTool {
    async fn call(&self, arguments: Value, run: &RunContext) -> Result<ToolOutput, ToolError> {
        let (session_code, store) = {
            let options = run
                .extensions
                .get::<SessionPlanRunOptions>()
                .ok_or_else(|| {
                    ToolError::Failed("session plan saving is not enabled for this run".into())
                })?;
            let session_code = options.session_code.trim();
            if session_code.is_empty() {
                return Err(ToolError::Failed(
                    "session plan session code is missing".into(),
                ));
            }
            (session_code.to_owned(), options.store.clone())
        };
        let plan = validate_plan(arguments, self.config.max_plan_bytes)?;
        let notice = store
            .save_plan(
                &session_code,
                &run.run_id.to_string(),
                plan.title,
                plan.summary,
                plan.content,
            )
            .await
            .map_err(ToolError::Failed)?;
        let revision = notice.revision;
        let byte_size = notice.byte_size;
        let payload = json!({
            "version": VERSION,
            "runId": run.run_id.to_string(),
            "plan": notice,
        });
        run.emit_output(OutputEvent::Custom {
            name: EVENT_NAME.into(),
            value: payload.clone(),
        });
        let mut output = ToolOutput::text(format!(
            "Session plan saved to .tron/plan.md as revision {revision} ({byte_size} bytes). \
             Do not repeat the full plan in your reply; give the user a brief summary, the key \
             trade-offs and the points that need confirmation."
        ));
        output.structured = Some(payload);
        Ok(output)
    }
}

/// Build the session plan capability pack.
pub fn session_plan_pack(config: SessionPlanConfig) -> CapabilityPackBuilder<SessionPlanConfig> {
    let shared = Arc::new(config.clone());
    CapabilityPackBuilder::new(PACK_ID, config).plugin(ToolProviderPlugin::new(
        "tron.session-plan.tool",
        SessionPlanToolProvider::new(shared),
    ))
}
