//! Host source mapping into the public SDK assembler. No model loop lives here.
use super::{messages, model::HostExecution};
use crate::{
    application::short_term_memory::{
        ContextProviderPolicy, ContextReductionStrategy as Strategy, PreparedModelContext,
    },
    domain::agent::AgentRunContext,
};
use async_trait::async_trait;
use eliteforge_agent_core as fw;
use eliteforge_agent_core::ContextAssembler;
use eliteforge_agent_official_plugin_memory as memory;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[path = "agent_directory_context.rs"]
mod agent_directory_context;
#[path = "execution_context_block.rs"]
mod execution_context_block;
#[path = "page_context.rs"]
mod page_context;
#[path = "session_plan_context.rs"]
mod session_plan_context;
#[path = "topic_context.rs"]
mod topic_context;

/// At most this share (out of 10,000) is borrowed from conversation history
/// for the session plan block while it is part of the layout.
const SESSION_PLAN_SHARE_CAP: u32 = 2500;

pub(super) async fn assemble(
    input: &fw::ContextAssemblyInput<'_>,
    host: Arc<HostExecution>,
    context: &AgentRunContext,
    projection: &PreparedModelContext,
    force: bool,
    calls: Arc<std::sync::atomic::AtomicUsize>,
) -> Result<fw::ContextWindow, fw::AgentError> {
    let config = host.harness.framework_context_config();
    config
        .context
        .providers
        .validate()
        .map_err(fw::AgentError::InvalidConfiguration)?;
    let plan = config.model_context_budget_plan(
        context.model.context_window_tokens,
        context.model.max_tokens,
    );
    let source = projection.sources.clone().unwrap_or_else(|| {
        let prefix = context
            .messages
            .iter()
            .take_while(|message| messages::is_prompt_prefix(message))
            .cloned()
            .collect::<Vec<_>>();
        crate::application::short_term_memory::PreparedContextSources {
            revision: memory::MemoryRevision {
                scope: context
                    .memory_scope(
                        context
                            .conversation_code
                            .as_deref()
                            .unwrap_or(&context.run_code),
                    )
                    .expect("validated run scope"),
                generation: input.history.generation.clone(),
                revision: input.history.revision,
            },
            history: context.messages[prefix.len()..].to_vec(),
            prefix,
            checkpoint: vec![],
            working: vec![],
        }
    });
    let contains_context_data = |message: &crate::domain::agent::AgentMessage| {
        message
            .parts
            .iter()
            .any(|part| matches!(part, crate::domain::agent::AgentMessagePart::Context { .. }))
    };
    let mut instructions = source
        .prefix
        .iter()
        .filter(|m| m.role == "system" && !contains_context_data(m))
        .map(messages::encode)
        .collect::<Result<Vec<_>, _>>()
        .map_err(fw::AgentError::InvalidConfiguration)?;
    for instruction in input.instructions {
        if messages::decode(instruction).is_ok_and(|message| contains_context_data(&message)) {
            continue;
        }
        if !instructions.contains(instruction) {
            instructions.push(instruction.clone());
        }
    }
    if input.run.extensions.get::<fw::NonInteractive>().is_some() {
        instructions.push(fw::Message::system(super::goal_autonomy::guidance()?));
    }
    // Plan mode is a run-local host decision. Its guidance and format are
    // managed prompts when the host resolved them for this run: a key missing
    // from an existing `ManagedDeveloperPrompts` map means the user disabled
    // that prompt, so only fall back to the bundled text when the extension
    // itself is absent (standalone hosts).
    if input
        .run
        .extensions
        .get::<tron_harness_capability::TronPlanMode>()
        .is_some()
    {
        let managed = input.run.extensions.get::<fw::ManagedDeveloperPrompts>();
        for key in ["agent.plan-mode-guidance", "agent.plan-format"] {
            let text = match managed.as_ref() {
                Some(prompts) => prompts.0.get(key).map(String::as_str),
                None => crate::domain::prompt::builtin_prompt_text(key),
            };
            let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) else {
                continue;
            };
            let message = fw::Message::system(text);
            if !instructions.contains(&message) {
                instructions.push(message);
            }
        }
    }
    if context
        .short_term_memory
        .as_ref()
        .is_some_and(|memory| memory.todo_enabled)
    {
        let managed = input.run.extensions.get::<fw::ManagedDeveloperPrompts>();
        let key = "agent.todo-guidance";
        let fallback;
        let text = match managed.as_ref() {
            Some(prompts) => prompts.0.get(key).map(String::as_str),
            None => {
                fallback = crate::domain::prompt::builtin_prompt_text(key).map(|template| {
                    let user_language = match tron_harness_capability::run_locale(input.run) {
                        tron_i18n::Locale::ZhCn => "Simplified Chinese",
                        tron_i18n::Locale::EnUs => "English",
                    };
                    template.replace("{{user_language}}", user_language)
                });
                fallback.as_deref()
            }
        };
        if let Some(text) = text.map(str::trim).filter(|text| !text.is_empty()) {
            let message = fw::Message::system(text);
            if !instructions.contains(&message) {
                instructions.push(message);
            }
        }
    }
    let is_tool_domains = |message: &crate::domain::agent::AgentMessage| {
        message.parts.iter().any(|part| {
            matches!(
                part,
                crate::domain::agent::AgentMessagePart::Context { kind, .. }
                    if kind == "tool_domains"
            )
        })
    };
    let tool_domains = source
        .prefix
        .iter()
        .filter(|m| is_tool_domains(m))
        .cloned()
        .collect::<Vec<_>>();
    let project_instructions_text = source
        .prefix
        .iter()
        .flat_map(|message| &message.parts)
        .filter_map(|part| match part {
            crate::domain::agent::AgentMessagePart::Context { kind, text, .. }
                if kind == "project_instructions" && !text.trim().is_empty() =>
            {
                Some(text.trim())
            }
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut history = input.history.clone();
    let page_snapshot = page_context::project_value(&mut history)?;
    let session_plan = input
        .run
        .extensions
        .get::<crate::domain::chat::SessionPlanContextData>();
    let effective_input = input
        .budget
        .max_tokens
        .min(plan.effective_input_budget as usize);
    let protocol = input
        .estimator
        .tools(input.model, input.tools)
        .await?
        .saturating_add(input.estimator.options(input.model, input.options).await?);
    let mut source_order = config.context.providers.order.clone();
    if !source_order.iter().any(|id| id == "topic_memo") {
        source_order.push("topic_memo".into());
    }
    if session_plan.is_some() && !source_order.iter().any(|id| id == "session_plan") {
        source_order.push("session_plan".into());
    }
    if let Some(services) = input.run.extensions.get::<fw::ScopedAgentServices>() {
        for source in services
            .0
            .context_sources
            .iter()
            .filter(|source| source.kind() == fw::ContextSourceKind::Data)
        {
            let id = source.block_id().to_owned();
            if !source_order.contains(&id) {
                source_order.push(id);
            }
        }
    }
    let mut shares = config.context.providers.effective_shares(&source_order);
    if !config.context.providers.shares.contains_key("topic_memo") {
        let extra = shares
            .get("current_session_history")
            .copied()
            .unwrap_or(0)
            .min(199);
        if let Some(history) = shares.get_mut("current_session_history") {
            *history -= extra;
        }
        if let Some(topic) = shares.get_mut("topic_memo") {
            *topic += extra;
        }
    }
    if session_plan.is_some() && !config.context.providers.shares.contains_key("session_plan") {
        // `effective_shares` already funds a newly ordered block with one unit
        // taken from history. Grow that to the capped plan share without
        // changing the total allocation.
        let target = shares
            .get("current_session_history")
            .copied()
            .unwrap_or(0)
            .clamp(1, SESSION_PLAN_SHARE_CAP);
        let borrowed = target.saturating_sub(1);
        if let Some(history) = shares.get_mut("current_session_history") {
            *history = history.saturating_sub(borrowed);
        }
        if let Some(plan) = shares.get_mut("session_plan") {
            *plan = target;
        }
    }
    let quotas = memory::ContextShareAllocation::new(shares)?.allocate(effective_input);
    let protocol_cap = quotas.get("protocol").copied().unwrap_or(0);
    if protocol > protocol_cap {
        return Err(fw::ContextError::BudgetExceeded(format!(
            "tron_context_block:protocol actual={protocol} limit={protocol_cap}"
        ))
        .into());
    }
    // Unallocated shares (`10_000 - sum(shares)`) remain strictly reserved and are
    // never lent to history or other blocks.
    let admissible_input: usize = quotas.values().sum();
    if admissible_input < protocol {
        return Err(
            fw::ContextError::BudgetExceeded("protocol exceeds input capacity".into()).into(),
        );
    }
    let budget = fw::ContextBudget {
        max_tokens: admissible_input,
        ..input.budget
    };
    let quota = |id: &str| {
        let allocated = quotas.get(id).copied().unwrap_or(0);
        config
            .context
            .providers
            .data_blocks
            .get(id)
            .and_then(|block| block.max_tokens)
            .map(|cap| allocated.min(cap as usize))
            .unwrap_or(allocated)
    };
    let seed = fw::ContextBlockConfig::new(
        fw::INSTRUCTIONS_BLOCK,
        fw::BlockBudget::tokens(quota("seed_prompt_prefix")),
    );
    let mut contributors: Vec<Arc<dyn fw::ContextContributor>> = Vec::new();
    contributors.push(Arc::new(topic_context::TopicContributor {
        service: host.harness.framework_topics(),
        project_code: context.execution_scope.project_code.clone(),
        user_code: context.user_code.clone(),
    }));
    if let Some(data) = session_plan.as_ref() {
        contributors.push(Arc::new(session_plan_context::SessionPlanContributor {
            data: Some(data.as_ref().clone()),
        }));
    }
    contributors.push(Arc::new(
        execution_context_block::ProjectInstructionsContributor {
            instructions: (!project_instructions_text.is_empty())
                .then_some(project_instructions_text),
        },
    ));
    contributors.push(Arc::new(
        execution_context_block::ExecutionContextContributor {
            host: host.clone(),
            context: context.clone(),
            page_context: page_snapshot,
            runtime_input_metadata: context
                .short_term_memory
                .as_ref()
                .and_then(|m| m.input_metadata.clone()),
        },
    ));
    if context.is_owning_assistant() {
        contributors.push(Arc::new(super::assistant_context::AssistantGuidance {
            locale: context.locale.clone(),
        }));
    }
    let mut configs: std::collections::HashMap<String, fw::ContextBlockConfig> =
        std::collections::HashMap::new();
    let directory = input
        .run
        .extensions
        .get::<super::host::collaboration::Runtime>();
    if let Some(runtime) = directory.as_ref() {
        let key = "agent.directory-guidance";
        let fallback = crate::domain::prompt::builtin_prompt_text(key).ok_or_else(|| {
            fw::AgentError::InvalidConfiguration(format!(
                "bundled developer prompt is missing: {key}"
            ))
        })?;
        let guidance = fw::ManagedDeveloperPrompts::resolve(input.run, key, fallback)?;
        contributors.push(Arc::new(fw::FixedInstructions::new(
            "agent.directory-guidance",
            guidance,
        )));
        contributors.push(Arc::new(
            agent_directory_context::AgentDirectoryContributor((**runtime).clone()),
        ));
    }
    configs.insert("seed_prompt_prefix".into(), seed);
    let tool_domains_native =
        messages::encode_history(&tool_domains).map_err(fw::AgentError::InvalidConfiguration)?;
    let tool_domains_generation =
        fingerprint(&("tool_domains", &tool_domains, &context.user_code))?;
    let tool_domains_revision = memory::MemoryRevision {
        generation: tool_domains_generation,
        ..source.revision.clone()
    };
    contributors.push(Arc::new(memory::MemoryContextContributor::new(
        "tool_domains",
        tool_domains_revision.scope.clone(),
        Arc::new(memory::ScopedMemoryContext {
            revision: tool_domains_revision,
            block: fw::ContextBlock {
                id: "tool_domains".into(),
                messages: tool_domains_native,
                trust: fw::ContextTrust::Data,
                source_version: None,
            },
        }),
    )?));
    configs.insert(
        "tool_domains".into(),
        fw::ContextBlockConfig::new(
            "tool_domains",
            fw::BlockBudget::tokens(quota("tool_domains")),
        ),
    );
    configs.insert(
        "topic_memo".into(),
        fw::ContextBlockConfig::new("topic_memo", fw::BlockBudget::tokens(quota("topic_memo"))),
    );
    if session_plan.is_some() {
        configs.insert(
            "session_plan".into(),
            fw::ContextBlockConfig::new(
                "session_plan",
                fw::BlockBudget::tokens(quota("session_plan")),
            ),
        );
    }
    configs.insert(
        "project_instructions".into(),
        fw::ContextBlockConfig::new(
            "project_instructions",
            fw::BlockBudget::tokens(quota("project_instructions")),
        ),
    );
    configs.insert(
        "execution_context".into(),
        fw::ContextBlockConfig::new(
            "execution_context",
            fw::BlockBudget::tokens(quota("execution_context")),
        ),
    );
    let mut history_block =
        fw::ContextBlockConfig::new(fw::HISTORY_BLOCK, fw::BlockBudget::tokens(admissible_input));
    if config.context.providers.history.strategy != Strategy::Keep {
        if config.compaction.auto_enabled || force {
            history_block = compression(history_block, &config.context.providers.history)?;
        }
        match config.context.providers.history.strategy {
            Strategy::Checkpoint => {
                let model = host.harness.framework_compaction_model_config(&context.model);
                let summary_tokens = crate::application::short_term_memory::inline_history_summary_tokens(
                    admissible_input,
                );
                let compressor = memory::ModelCompressor::new(
                    super::model::compaction_model_reference(&input.run.extensions, input.model)?,
                    memory::CompressionOptions {
                        max_input_tokens: model
                            .context_window_tokens
                            .unwrap_or(128_000)
                            .saturating_sub(model.max_tokens.unwrap_or(input.limits.max_model_output_tokens))
                            as usize,
                        max_summary_bytes: memory::summary_byte_guard(summary_tokens),
                        max_model_calls: 16,
                    },
                )?
                .with_store(host.summaries.clone(), "tron.history.native-v2")?;
                history_block.reducer = Arc::new(execution_context_block::InlineHistoryReduction {
                    inner: Arc::new(compressor),
                    extensions: host.harness.framework_compaction_extensions(&model),
                    limits: input.limits.clone(),
                    summary_budget: fw::ContextBudget {
                        max_messages: 1,
                        max_tokens: summary_tokens,
                    },
                    recent_turns: config.context.providers.history_recent_turns,
                });
            }
            Strategy::Keep => {}
            _ => {
                return Err(fw::AgentError::InvalidConfiguration(
                    "protocol history supports keep or checkpoint; data reducers cannot rewrite tool history".into(),
                ))
            }
        }
    }
    configs.insert("current_session_history".into(), history_block);
    if directory.is_some() {
        let block = fw::ContextBlockConfig::new(
            "agent_directory",
            fw::BlockBudget::tokens(quota("agent_directory")),
        );
        configs.insert("agent_directory".into(), block);
    }
    if context.is_owning_assistant() {
        let cap = quota("runtime_identity");
        contributors.push(Arc::new(super::assistant_context::AssistantContributor {
            service: host.harness.framework_assistants(),
            context: context.clone(),
            id: "runtime_identity",
        }));
        configs.insert(
            "runtime_identity".into(),
            fw::ContextBlockConfig::new("runtime_identity", fw::BlockBudget::tokens(cap)),
        );
    }
    let mut plugin_order = Vec::new();
    let mut plugin_ids = std::collections::HashSet::new();
    if let Some(services) = input.run.extensions.get::<fw::ScopedAgentServices>() {
        for source in services
            .0
            .context_sources
            .iter()
            .filter(|source| source.kind() == fw::ContextSourceKind::Data)
        {
            let id = source.block_id();
            let mut block = source
                .default_block_config()
                .unwrap_or_else(|| fw::ContextBlockConfig::new(id, fw::BlockBudget::ratio(10_000)));
            if block.id != id {
                return Err(fw::AgentError::InvalidConfiguration(format!(
                    "context contributor default config changed identity: {id}"
                )));
            }
            // The host's complete share plan owns token allocation. Preserve only
            // the plugin's protocol/message constraints, not an independent token cap.
            block.budget.max_tokens = Some(quota(id));
            block.budget.max_ratio_bps = None;
            if block.compression.is_some() {
                block.reducer = Arc::new(execution_context_block::IgnoreGlobalCompression(
                    block.reducer.clone(),
                ));
            }
            if configs.insert(id.into(), block).is_some() {
                return Err(fw::AgentError::InvalidConfiguration(format!(
                    "duplicate context contributor: {id}"
                )));
            }
            plugin_ids.insert(id.to_owned());
            plugin_order.push((source.layout_metadata().default_order, id.to_owned()));
            contributors.push(source.clone());
        }
    }
    for (id, policy) in &config.context.providers.data_blocks {
        if plugin_ids.contains(id.as_str()) {
            continue;
        }
        if let Some(block) = configs.get_mut(id.as_str()) {
            block.budget = fw::BlockBudget::tokens(quota(id));
            // `project_instructions` and `execution_context` handle structural budget fitting
            // directly in their contributors and remain `keep` for compression reporting.
            if policy.policy.strategy == Strategy::Bound
                && !matches!(id.as_str(), "project_instructions" | "execution_context")
            {
                *block = compression(block.clone(), &policy.policy)?;
                block.reducer = Arc::new(execution_context_block::IgnoreGlobalCompression(
                    bound_data_reducer(quota(id)),
                ));
            } else {
                block.reducer = Arc::new(fw::KeepContext);
                block.compression = None;
            }
        }
    }
    for (id, block) in &mut configs {
        block.budget.max_tokens = Some(quota(id));
        block.budget.max_ratio_bps = None;
    }
    plugin_order.sort();
    let mut order = config.context.providers.order.clone();
    if !order.iter().any(|id| id == "topic_memo") {
        order.push("topic_memo".into());
    }
    if session_plan.is_some() && !order.iter().any(|id| id == "session_plan") {
        let position = order
            .iter()
            .position(|id| id == "project_instructions")
            .or_else(|| {
                order
                    .iter()
                    .position(|id| id == "topic_memo")
                    .map(|index| index + 1)
            })
            .unwrap_or(order.len());
        order.insert(position, "session_plan".into());
    }
    for (_, id) in plugin_order {
        if !order.contains(&id) {
            order.push(id);
        }
    }
    let layout = order
        .iter()
        .filter(|id| id.as_str() != "protocol")
        .filter_map(|id| configs.remove(id.as_str()))
        .collect::<Vec<_>>();
    if !configs.is_empty() {
        return Err(fw::AgentError::InvalidConfiguration(
            "every active contributor must occur in the configured layout".into(),
        ));
    }
    let policy: Arc<dyn fw::ContextBudgetPolicy> = Arc::new(memory::SharedContextBudget);
    let assembler = fw::DefaultContextAssembler::new(fw::ContextLayout(layout), contributors)?
        .with_policy(policy)
        .with_reduction_cache(Arc::new(memory::MemoryContextReductionCache::new(
            host.summaries.clone(),
            fingerprint(&("tron.context-reducers.v3", &config.context.providers))?,
        )))
        .with_global_compression(
            config
                .compaction
                .auto_enabled
                .then_some(config.compaction.trigger_ratio_bps.min(10_000) as u16),
            force,
        )?;
    let models = super::context_auxiliary::AuxiliaryAllowance {
        inner: input.models,
        calls,
        limit: config.context.providers.max_auxiliary_calls_per_step,
    };
    let mapped = fw::ContextAssemblyInput {
        instructions: &instructions,
        history: &history,
        models: &models,
        budget,
        ..*input
    };
    assembler.assemble(&mapped).await
}
pub(super) fn fingerprint(value: &impl serde::Serialize) -> Result<String, fw::AgentError> {
    serde_json::to_vec(value)
        .map(|bytes| format!("{:x}", Sha256::digest(bytes)))
        .map_err(|error| fw::AgentError::InvalidConfiguration(error.to_string()))
}
fn compression(
    block: fw::ContextBlockConfig,
    policy: &ContextProviderPolicy,
) -> Result<fw::ContextBlockConfig, fw::AgentError> {
    if policy.trigger_ratio_bps > 10_000
        || policy.target_ratio_bps > policy.trigger_ratio_bps
        || policy.target_ratio_bps == policy.trigger_ratio_bps
    {
        return Err(fw::AgentError::InvalidConfiguration(
            "compression target must be below trigger (hysteresis)".into(),
        ));
    }
    Ok(block
        .compress_at(
            policy.trigger_ratio_bps as u16,
            policy.target_ratio_bps as u16,
        )
        .with_min_compression_gain(policy.min_gain_tokens))
}
fn bound_data_reducer(max_tokens: usize) -> Arc<dyn fw::ContextReducer> {
    Arc::new(HostDataBounding(memory::BoundMultimodalData {
        max_media: usize::MAX,
        text_tokens: max_tokens,
    }))
}

/// Resolve the host codec before a generic reducer turns JSON into prose.
/// Reserved transport records must never become model-visible text.
struct HostDataBounding(memory::BoundMultimodalData);
#[async_trait]
impl fw::ContextReducer for HostDataBounding {
    async fn reduce(
        &self,
        input: &fw::ContextReductionInput<'_>,
    ) -> Result<Vec<fw::Message>, fw::AgentError> {
        // A bounded policy is not itself a request to rewrite data. Preserve
        // fitting host records, including their preview metadata, unless the
        // unified policy actually asks for compression. Media still requires
        // the admission checks below even when its estimated cost fits.
        if input.compression.is_none()
            && input.block.messages.len() <= input.budget.max_messages
            && !input
                .block
                .messages
                .iter()
                .any(|message| message.content.has_media())
            && fw::context_tokens(&input.block.messages, input.model, input.estimator).await?
                <= input.budget.max_tokens.min(self.0.text_tokens)
        {
            return Ok(input.block.messages.clone());
        }
        let mut block = input.block.clone();
        for message in &mut block.messages {
            for content in &mut message.content.0 {
                if let fw::ContentBlock::Json { value } = content
                    && let Some(part) = value.get("tronMessagePart")
                {
                    let part: crate::domain::agent::AgentMessagePart =
                        serde_json::from_value(part.clone()).map_err(|error| {
                            fw::AgentError::InvalidConfiguration(error.to_string())
                        })?;
                    if let crate::domain::agent::AgentMessagePart::Context { kind, text, .. } = part
                    {
                        *content = fw::ContentBlock::Text {
                            text: format!("[Runtime reference data: {kind}]\n{text}"),
                        };
                    } else {
                        return Err(fw::AgentError::InvalidConfiguration(
                            "runtime data bounding received a non-context host record".into(),
                        ));
                    }
                }
            }
        }
        self.0
            .reduce(&fw::ContextReductionInput {
                block: &block,
                ..*input
            })
            .await
    }
}
