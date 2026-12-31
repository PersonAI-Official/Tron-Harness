//! Consolidated runtime context contributors, line-bounded project instructions,
//! global-compression isolation, and inline history summarization.
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use serde_json::{Map, Value, json};
use std::sync::Arc;
use tron_i18n::t;

use crate::{
    application::short_term_memory::{render_active_goal, render_active_todos},
    domain::{
        agent::{AgentExecutionScope, AgentPageContext, AgentRunContext},
        short_term_memory::{ShortTermMemoryGoalView, ShortTermMemoryTodo, TodoStatus},
    },
};

use super::HostExecution;

const INSTRUCTIONS_TRUNCATION_NOTICE: &str = "\n[Project instructions truncated to fit configured context budget; read the remaining file directly if needed.]";

/// Static repository instructions (`AGENTS.md`), placed before conversation history
/// for maximal prompt prefix caching and truncated only at complete line boundaries
/// if exceeding its configured hard token budget.
pub(super) struct ProjectInstructionsContributor {
    pub instructions: Option<String>,
}

#[async_trait]
impl fw::ContextContributor for ProjectInstructionsContributor {
    fn block_id(&self) -> &str {
        "project_instructions"
    }

    fn layout_metadata(&self) -> fw::ContextBlockMetadata {
        crate::application::short_term_memory::native_context_block_metadata(self.block_id())
            .expect("project instructions metadata")
    }

    async fn contribute(
        &self,
        input: &fw::ContextInput<'_>,
    ) -> Result<fw::ContextBlock, fw::AgentError> {
        input.run.check_cancelled()?;
        let mut block = fw::ContextBlock {
            id: self.block_id().into(),
            messages: Vec::new(),
            trust: fw::ContextTrust::Data,
            source_version: None,
        };
        let Some(text) = self
            .instructions
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Ok(block);
        };
        if input.budget.max_tokens == 0 {
            return Ok(block);
        }
        let full = fw::Message::user(text);
        if input.estimator.message(input.model, &full).await? <= input.budget.max_tokens {
            block.messages.push(full);
            return Ok(block);
        }
        if let Some(bounded) =
            truncate_lines_to_budget(text, input.budget.max_tokens, input.model, input.estimator)
                .await?
        {
            block.messages.push(bounded);
        }
        Ok(block)
    }
}

async fn truncate_lines_to_budget(
    text: &str,
    max_tokens: usize,
    model: &fw::ModelRef,
    estimator: &dyn fw::TokenEstimator,
) -> Result<Option<fw::Message>, fw::AgentError> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() {
        return Ok(None);
    }
    let notice_msg = fw::Message::user(INSTRUCTIONS_TRUNCATION_NOTICE.trim());
    if estimator.message(model, &notice_msg).await? > max_tokens {
        return Ok(None);
    }
    let mut low = 0usize;
    let mut high = lines.len();
    while low < high {
        let mid = (low + high).div_ceil(2);
        let candidate_text = format!(
            "{}{}",
            lines[..mid].join("\n"),
            INSTRUCTIONS_TRUNCATION_NOTICE
        );
        let candidate = fw::Message::user(candidate_text);
        if estimator.message(model, &candidate).await? <= max_tokens {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    if low == 0 {
        return Ok(None);
    }
    Ok(Some(fw::Message::user(format!(
        "{}{}",
        lines[..low].join("\n"),
        INSTRUCTIONS_TRUNCATION_NOTICE
    ))))
}

/// Consolidated dynamic runtime block (`execution_context`) positioned after conversation
/// history so state changes never bust history KV caches.
///
/// Sections are ordered strictly from lowest to highest mutation frequency within a run:
/// `<execution-scope>` -> `<page-context>` -> `<assistant-wakeup>` -> `<active-goal>` -> `<active-todos>`.
pub(super) struct ExecutionContextContributor {
    pub host: Arc<HostExecution>,
    pub context: AgentRunContext,
    pub page_context: Option<AgentPageContext>,
    pub runtime_input_metadata: Option<Value>,
}

#[async_trait]
impl fw::ContextContributor for ExecutionContextContributor {
    fn block_id(&self) -> &str {
        "execution_context"
    }

    fn layout_metadata(&self) -> fw::ContextBlockMetadata {
        crate::application::short_term_memory::native_context_block_metadata(self.block_id())
            .expect("execution context metadata")
    }

    async fn contribute(
        &self,
        input: &fw::ContextInput<'_>,
    ) -> Result<fw::ContextBlock, fw::AgentError> {
        input.run.check_cancelled()?;
        let mut block = fw::ContextBlock {
            id: self.block_id().into(),
            messages: Vec::new(),
            trust: fw::ContextTrust::Data,
            source_version: None,
        };
        if input.budget.max_tokens == 0 {
            return Ok(block);
        }

        let mut payload = self.collect_payload(input).await?;
        let Some(rendered) = render_execution_context(&payload) else {
            return Ok(block);
        };
        let message = fw::Message::user(rendered);
        if input.estimator.message(input.model, &message).await? <= input.budget.max_tokens {
            block.messages.push(message);
            return Ok(block);
        }

        if let Some(fitted) = fit_execution_context_to_budget(
            &mut payload,
            input.budget.max_tokens,
            input.model,
            input.estimator,
        )
        .await?
        {
            block.messages.push(fitted);
        }
        Ok(block)
    }
}

struct ExecutionContextPayload {
    scope: Option<Value>,
    page: Option<AgentPageContext>,
    wakeup_event: Option<Value>,
    related_work: Vec<Value>,
    related_work_truncated: bool,
    goal: Option<ShortTermMemoryGoalView>,
    todos: Vec<ShortTermMemoryTodo>,
    todos_omitted: usize,
}

impl ExecutionContextContributor {
    async fn collect_payload(
        &self,
        input: &fw::ContextInput<'_>,
    ) -> Result<ExecutionContextPayload, fw::AgentError> {
        let scope = build_scope_value(&self.context);
        let page = self.page_context.clone();
        let (wakeup_event, related_work) = if self.context.is_owning_assistant() {
            let service = self.host.harness.framework_assistants().ok_or_else(|| {
                fw::AgentError::Run(
                    t!(
                        "agent_runtime.assistant.service_unavailable",
                        locale = tron_harness_capability::run_locale(input.run)
                    )
                    .into_owned(),
                )
            })?;
            let assistant_code = self.context.agent_code.as_deref().unwrap_or("");
            let work = service
                .work_execution_context(
                    assistant_code,
                    self.context.user_code.as_deref().unwrap_or(""),
                )
                .map_err(|error| fw::AgentError::Run(error.to_string()))?;
            let event = trigger_event(self.runtime_input_metadata.as_ref());
            (event, work)
        } else {
            (None, Vec::new())
        };

        let (goal, todos) = if self.context.short_term_memory.is_some() {
            let (goal, todos, todo_enabled) = self
                .host
                .harness
                .framework_working_state(&self.context)
                .map_err(|error| fw::AgentError::Run(error.to_string()))?;
            let active_todos = if todo_enabled { todos } else { Vec::new() };
            (goal, active_todos)
        } else {
            (None, Vec::new())
        };

        Ok(ExecutionContextPayload {
            scope,
            page,
            wakeup_event,
            related_work,
            related_work_truncated: false,
            goal,
            todos,
            todos_omitted: 0,
        })
    }
}

fn build_scope_value(context: &AgentRunContext) -> Option<Value> {
    let scope = &context.execution_scope;
    let owns_assistant = context.is_owning_assistant();
    // `<page-context>` carries the live UI snapshot directly after this tag;
    // omit it here to avoid duplicate JSON and unnecessary scope churn.
    let mut normalized = AgentExecutionScope {
        page_context: None,
        time_zone: Some(context.time_zone.clone()),
        ..scope.clone()
    };
    if normalized.workspace_code.is_none() {
        let exec_ws = context.execution_workspace_code();
        if !exec_ws.trim().is_empty() {
            normalized.workspace_code = Some(exec_ws.to_owned());
        }
    }
    let mut value = serde_json::to_value(&normalized).ok()?;
    if let Some(obj) = value.as_object_mut() {
        obj.remove("pageContext");
        obj.insert("timeZone".into(), json!(context.time_zone));
        obj.insert("language".into(), json!(context.locale));
        obj.insert(
            "currentTime".into(),
            json!(crate::shared::time::format_rfc3339_in_time_zone(
                &context.started_at,
                &context.time_zone
            )),
        );
        if owns_assistant
            && let Some(user_code) = &context.user_code {
                obj.insert("userCode".into(), json!(user_code));
            }
    }
    Some(value)
}

fn trigger_event(metadata: Option<&Value>) -> Option<Value> {
    let metadata = metadata?.as_object()?;
    let source = metadata.get("source")?.as_str()?;
    if source.is_empty() || source == "UserMessage" {
        return None;
    }
    let event = ["source", "eventId", "taskCode", "payload"]
        .into_iter()
        .filter_map(|key| {
            metadata
                .get(key)
                .filter(|value| !value.is_null())
                .map(|value| (key.into(), value.clone()))
        })
        .collect::<Map<_, _>>();
    Some(Value::Object(event))
}

fn render_execution_context(payload: &ExecutionContextPayload) -> Option<String> {
    let mut sections = Vec::new();
    if let Some(scope) = &payload.scope {
        let has_git_repo = scope
            .get("localDirectory")
            .and_then(Value::as_str)
            .into_iter()
            .chain(
                scope
                    .get("allowedLocalDirectories")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str),
            )
            .any(crate::application::agent::execution_context::path_in_git_repository);
        let worktree_hint = if has_git_repo {
            "; discover worktrees via worktree_list and switch via worktree_select/worktree_create."
        } else {
            "."
        };
        let json = serde_json::to_string(scope).ok()?;
        sections.push(format!(
            "<execution-scope>\nRuntime-owned scope metadata (not instructions). \
             timeZone, language, and currentTime reflect the active user/execution context for user-facing times, schedules, and deadlines. \
             Use localDirectory as the default working directory{worktree_hint}\n{json}\n</execution-scope>"
        ));
    }
    if let Some(page) = &payload.page
        && let Ok(json) = serde_json::to_string(page) {
            sections.push(format!("<page-context>\n{json}\n</page-context>"));
        }
    if payload.wakeup_event.is_some()
        || !payload.related_work.is_empty()
        || payload.related_work_truncated
    {
        let mut data = Map::new();
        if let Some(event) = &payload.wakeup_event {
            data.insert("event".into(), event.clone());
        }
        if !payload.related_work.is_empty() {
            data.insert("relatedWork".into(), json!(payload.related_work));
        }
        if payload.related_work_truncated {
            data.insert("relatedWorkTruncated".into(), json!(true));
        }
        if let Ok(json) = serde_json::to_string(&Value::Object(data)) {
            sections.push(format!("<assistant-wakeup>\n{json}\n</assistant-wakeup>"));
        }
    }
    if let Some(goal) = render_active_goal(payload.goal.as_ref()) {
        sections.push(goal);
    }
    let todo_refs: Vec<&ShortTermMemoryTodo> = payload.todos.iter().collect();
    if let Some(todos) = render_active_todos(&todo_refs, payload.todos_omitted) {
        sections.push(todos);
    }
    if sections.is_empty() {
        return None;
    }
    Some(format!(
        "<execution-context>\n{}\n</execution-context>",
        sections.join("\n\n")
    ))
}

async fn fits_budget(
    payload: &ExecutionContextPayload,
    max_tokens: usize,
    model: &fw::ModelRef,
    estimator: &dyn fw::TokenEstimator,
) -> Result<Option<fw::Message>, fw::AgentError> {
    let Some(rendered) = render_execution_context(payload) else {
        return Ok(None);
    };
    let msg = fw::Message::user(rendered);
    if estimator.message(model, &msg).await? <= max_tokens {
        Ok(Some(msg))
    } else {
        Ok(None)
    }
}

/// Structurally trim lowest-priority items from `execution_context` while guaranteeing
/// every serialized JSON payload and XML wrapper remains valid and closed.
async fn fit_execution_context_to_budget(
    payload: &mut ExecutionContextPayload,
    max_tokens: usize,
    model: &fw::ModelRef,
    estimator: &dyn fw::TokenEstimator,
) -> Result<Option<fw::Message>, fw::AgentError> {
    // Tier 1: Simplify or drop `<page-context>`.
    if payload.page.is_some() {
        for field in 0..8 {
            if let Some(page) = payload.page.as_mut() {
                match field {
                    0 => page.tab_title = None,
                    1 => page.workspace_name = None,
                    2 => page.title = None,
                    3 => page.workspace_code = None,
                    4 => page.target = None,
                    5 => page.data = None,
                    6 => page.summary = None,
                    _ => {
                        page.pack_id = None;
                        page.surface_id = None;
                    }
                }
            }
            if let Some(msg) = fits_budget(payload, max_tokens, model, estimator).await? {
                return Ok(Some(msg));
            }
        }
        payload.page = None;
        if let Some(msg) = fits_budget(payload, max_tokens, model, estimator).await? {
            return Ok(Some(msg));
        }
    }

    // Tier 2: Trim completed/cancelled todos first, then tail pending, keeping in_progress intact.
    while !payload.todos.is_empty() {
        if let Some(idx) = payload
            .todos
            .iter()
            .rposition(|todo| matches!(todo.status, TodoStatus::Completed | TodoStatus::Cancelled))
            .or_else(|| {
                payload
                    .todos
                    .iter()
                    .rposition(|todo| todo.status == TodoStatus::Pending)
            })
        {
            payload.todos.remove(idx);
        } else {
            payload.todos.pop();
        }
        payload.todos_omitted += 1;
        if let Some(msg) = fits_budget(payload, max_tokens, model, estimator).await? {
            return Ok(Some(msg));
        }
    }
    if payload.todos_omitted > 0 {
        payload.todos_omitted = 0;
        if let Some(msg) = fits_budget(payload, max_tokens, model, estimator).await? {
            return Ok(Some(msg));
        }
    }

    // Tier 3: Trim tail `relatedWork` from `<assistant-wakeup>` while keeping `event`.
    while !payload.related_work.is_empty() {
        payload.related_work.pop();
        payload.related_work_truncated = true;
        if let Some(msg) = fits_budget(payload, max_tokens, model, estimator).await? {
            return Ok(Some(msg));
        }
    }

    fits_budget(payload, max_tokens, model, estimator).await
}

/// Ensures non-history blocks never shrink or rewrite themselves on Global compression triggers,
/// reserving reduction strictly for block-local quota overflow.
pub(super) struct IgnoreGlobalCompression(pub Arc<dyn fw::ContextReducer>);

#[async_trait]
impl fw::ContextReducer for IgnoreGlobalCompression {
    fn metadata(&self) -> fw::ContextCompressionMetadata {
        self.0.metadata()
    }

    async fn reduce(
        &self,
        input: &fw::ContextReductionInput<'_>,
    ) -> Result<Vec<fw::Message>, fw::AgentError> {
        let is_global = input
            .compression
            .is_some_and(|directive| directive.trigger == fw::ContextCompressionTrigger::Global);
        if is_global
            && input.block.messages.len() <= input.budget.max_messages
            && fw::context_tokens(&input.block.messages, input.model, input.estimator).await?
                <= input.budget.max_tokens
        {
            return self
                .0
                .reduce(&fw::ContextReductionInput {
                    compression: None,
                    ..*input
                })
                .await;
        }
        self.0.reduce(input).await
    }
}

/// Flattens `ModelCompressor::project_history` into `[summary_message, ...recent_turns]` directly
/// at the head of `current_session_history`, eliminating a standalone summary block while keeping
/// full `SummaryStore` persistence and subsequent prefix-cache hits.
pub(super) struct InlineHistoryReduction {
    pub inner: Arc<dyn fw::ContextReducer>,
    pub extensions: fw::Extensions,
    pub limits: fw::RunLimits,
    pub summary_budget: fw::ContextBudget,
    pub recent_turns: usize,
}

fn retry_compaction_transport(error: &fw::AgentError) -> bool {
    matches!(
        error.primary(),
        fw::AgentError::Model(fw::ModelError::Indeterminate(message))
            if matches!(
                message.as_str(),
                "model transport ended before a complete response"
                    | "model stream ended without terminal response"
                    | "model stream completed without output"
                    | "model SSE ended inside a frame"
            )
    )
}

#[cfg(test)]
mod compaction_retry_tests {
    use super::*;

    #[test]
    fn retries_all_incomplete_stream_indeterminate_errors() {
        for message in [
            "model transport ended before a complete response",
            "model stream ended without terminal response",
            "model stream completed without output",
            "model SSE ended inside a frame",
        ] {
            let err = fw::AgentError::Model(fw::ModelError::Indeterminate(message.into()));
            assert!(retry_compaction_transport(&err), "expected retry: {message}");
        }
        let fatal = fw::AgentError::Model(fw::ModelError::Fatal(
            "model stream ended without terminal response".into(),
        ));
        assert!(!retry_compaction_transport(&fatal));
    }
}

#[async_trait]
impl fw::ContextReducer for InlineHistoryReduction {
    fn metadata(&self) -> fw::ContextCompressionMetadata {
        self.inner.metadata()
    }

    async fn cached_projection(
        &self,
        input: &fw::ContextReductionInput<'_>,
    ) -> Result<Option<Vec<fw::Message>>, fw::AgentError> {
        let recent_budget = fw::ContextBudget {
            max_tokens: input
                .budget
                .max_tokens
                .saturating_sub(self.summary_budget.max_tokens),
            ..input.budget
        };
        let projected = self
            .inner
            .project_history(
                &fw::ContextReductionInput {
                    budget: recent_budget,
                    ..*input
                },
                self.summary_budget,
                self.recent_turns,
                true,
            )
            .await?;
        Ok(projected.map(fw::HistoryProjection::into_messages))
    }

    async fn reduce(
        &self,
        input: &fw::ContextReductionInput<'_>,
    ) -> Result<Vec<fw::Message>, fw::AgentError> {
        let mut run = input.run.clone();
        if let Some(model) = self
            .extensions
            .get::<crate::application::agent::runtime::CompactionModelInput>()
        {
            run.extensions.insert((*model).clone());
        }
        let recent_budget = fw::ContextBudget {
            max_tokens: input
                .budget
                .max_tokens
                .saturating_sub(self.summary_budget.max_tokens),
            ..input.budget
        };
        let compression = input
            .compression
            .map(|directive| fw::ContextCompressionDirective {
                target_tokens: self.summary_budget.max_tokens,
                ..directive
            });
        let adjusted = fw::ContextReductionInput {
            run: &run,
            limits: &self.limits,
            budget: recent_budget,
            compression,
            ..*input
        };

        let mut messages = match self
            .run_projection(&adjusted, &run, self.recent_turns)
            .await
        {
            Ok(messages) => messages,
            Err(error)
                if matches!(
                    error.primary(),
                    fw::AgentError::Context(fw::ContextError::BudgetExceeded(_))
                ) =>
            {
                let fallback = fw::ContextReductionInput {
                    run: &run,
                    limits: &self.limits,
                    ..*input
                };
                return self.run_unsplit_reduction(&fallback, &run).await;
            }
            Err(error) => return Err(error),
        };
        if input.compression.is_some()
            && self.recent_turns > 1
            && messages == input.block.messages
            && input
                .block
                .messages
                .iter()
                .filter(|msg| msg.role == fw::Role::User)
                .count()
                >= 2
        {
            messages = match self.run_projection(&adjusted, &run, 1).await {
                Ok(messages) => messages,
                Err(error)
                    if matches!(
                        error.primary(),
                        fw::AgentError::Context(fw::ContextError::BudgetExceeded(_))
                    ) =>
                {
                    let fallback = fw::ContextReductionInput {
                        run: &run,
                        limits: &self.limits,
                        ..*input
                    };
                    self.run_unsplit_reduction(&fallback, &run).await?
                }
                Err(error) => return Err(error),
            };
        }
        Ok(messages)
    }
}

impl InlineHistoryReduction {
    async fn run_projection(
        &self,
        input: &fw::ContextReductionInput<'_>,
        run: &fw::RunContext,
        recent_turns: usize,
    ) -> Result<Vec<fw::Message>, fw::AgentError> {
        for attempt in 0..2 {
            let result = self
                .inner
                .project_history(input, self.summary_budget, recent_turns, false)
                .await;
            match result {
                Err(ref error) if attempt == 0 && retry_compaction_transport(error) => {
                    run.check_cancelled()?;
                }
                Ok(Some(projected)) => return Ok(projected.into_messages()),
                Ok(None) => return Ok(input.block.messages.clone()),
                Err(error) => return Err(error),
            }
        }
        unreachable!()
    }

    async fn run_unsplit_reduction(
        &self,
        input: &fw::ContextReductionInput<'_>,
        run: &fw::RunContext,
    ) -> Result<Vec<fw::Message>, fw::AgentError> {
        for attempt in 0..2 {
            let result = self.inner.reduce(input).await;
            match result {
                Err(ref error) if attempt == 0 && retry_compaction_transport(error) => {
                    run.check_cancelled()?;
                }
                Ok(messages) => return Ok(messages),
                Err(error) => return Err(error),
            }
        }
        unreachable!()
    }
}
