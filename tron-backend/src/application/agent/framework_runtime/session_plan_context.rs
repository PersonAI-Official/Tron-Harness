//! Persisted session plan context: the current plan while planning, and the
//! approved revision as the execution contract after approval.
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use tron_i18n::t;

use crate::domain::chat::{SessionPlanContextData, SessionPlanStatus};

pub(super) struct SessionPlanContributor {
    pub data: Option<SessionPlanContextData>,
}

#[async_trait]
impl fw::ContextContributor for SessionPlanContributor {
    fn block_id(&self) -> &str {
        "session_plan"
    }

    fn layout_metadata(&self) -> fw::ContextBlockMetadata {
        crate::application::short_term_memory::native_context_block_metadata(self.block_id())
            .expect("session plan context metadata")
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
        let Some(data) = self.data.as_ref() else {
            return Ok(block);
        };
        let metadata = &data.metadata;
        let plan_mode = input
            .run
            .extensions
            .get::<tron_harness_capability::TronPlanMode>()
            .is_some();
        let locale = tron_harness_capability::run_locale(input.run);
        let path = metadata.relative_path.as_str();
        // Plan mode keeps an existing draft (or a previously approved plan that
        // is being revised) in front of the model across turns and compaction.
        // Execution mode only ever treats an approved revision as its contract.
        let (head, tail) = if plan_mode {
            if !matches!(
                metadata.status,
                SessionPlanStatus::Draft | SessionPlanStatus::Approved
            ) {
                return Ok(block);
            }
            let heading = t!(
                "agent_runtime.context.session_plan.head",
                locale = locale,
                title = single_line(&metadata.title),
                revision = metadata.revision,
                status = status_code(metadata.status),
                path = path,
            );
            (format!("{heading}\n"), String::new())
        } else {
            if metadata.status != SessionPlanStatus::Approved {
                return Ok(block);
            }
            let guidance = t!(
                "agent_runtime.context.session_plan.approved_guidance",
                locale = locale,
            )
            .into_owned();
            let opening = format!(
                "<approved-session-plan revision=\"{}\" title=\"{}\">",
                metadata.revision,
                xml_attribute(&metadata.title),
            );
            (
                format!("{guidance}\n{opening}\n"),
                "\n</approved-session-plan>".to_owned(),
            )
        };
        let content = data.content.trim_end();
        let source_version = format!("{}:{}", metadata.plan_id, metadata.revision);
        let full = fw::Message::user(format!("{head}{content}{tail}"));
        if input.estimator.message(input.model, &full).await? <= input.budget.max_tokens {
            block.messages.push(full);
            block.source_version = Some(source_version);
            return Ok(block);
        }
        // Reserve the truncation note and binary-search the longest prefix of
        // the plan body (by characters, never bytes) that still fits together
        // with the header, note, and closing wrapper.
        let marker = t!(
            "agent_runtime.context.session_plan.truncated",
            locale = locale,
            path = path,
        );
        let characters: Vec<char> = content.chars().collect();
        let candidate = |take: usize| -> String {
            let mut text = String::with_capacity(head.len() + marker.len() + tail.len());
            text.push_str(&head);
            text.extend(characters.iter().take(take));
            text.push_str(&marker);
            text.push_str(&tail);
            text
        };
        let budget = input.budget.max_tokens;
        if input
            .estimator
            .message(input.model, &fw::Message::user(candidate(0)))
            .await?
            > budget
        {
            // Even the framing cannot fit. A standalone truncation notice still
            // tells the model a plan exists and where its full body lives.
            let notice = fw::Message::user(marker.trim());
            if input.estimator.message(input.model, &notice).await? <= budget {
                block.messages.push(notice);
                block.source_version = Some(source_version);
            }
            return Ok(block);
        }
        let mut low = 0usize;
        let mut high = characters.len();
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            let probe = fw::Message::user(candidate(mid));
            if input.estimator.message(input.model, &probe).await? <= budget {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        block.messages.push(fw::Message::user(candidate(low)));
        block.source_version = Some(source_version);
        Ok(block)
    }
}

fn status_code(status: SessionPlanStatus) -> &'static str {
    match status {
        SessionPlanStatus::Draft => "DRAFT",
        SessionPlanStatus::Approved => "APPROVED",
        SessionPlanStatus::Superseded => "SUPERSEDED",
    }
}

fn single_line(title: &str) -> String {
    title
        .replace('\n', " ")
        .replace('\r', " ")
        .trim()
        .to_owned()
}

/// Escape a title used inside the approved-plan tag attribute so a title with
/// quotes or markup cannot break the wrapper markup.
fn xml_attribute(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\n' | '\r' | '\t' => escaped.push(' '),
            _ => escaped.push(character),
        }
    }
    escaped
}
