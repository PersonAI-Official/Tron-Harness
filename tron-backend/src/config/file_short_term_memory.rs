use serde::Deserialize;

use crate::config::percentage::optional_ratio;

use crate::application::short_term_memory::{
    CompactionPolicyConfig, ContextBlockBudgetConfig, ContextBlockBudgets, ContextBudgetConfig,
    GoalLoopConfig, ShortTermMemoryConfig,
};

impl ShortTermMemoryConfig {
    pub(super) fn apply_overrides(&mut self, overrides: ShortTermMemoryFileConfig) {
        if let Some(value) = overrides.context {
            self.context.apply_overrides(value);
        }
        if let Some(value) = overrides.compaction {
            self.compaction.apply_overrides(value);
        }
        if let Some(value) = overrides.goal_loop {
            self.goal_loop.apply_overrides(value);
        }
    }
}

impl ContextBudgetConfig {
    fn apply_overrides(&mut self, overrides: ContextBudgetFileConfig) {
        if let Some(value) = overrides.default_context_window_tokens {
            self.default_context_window_tokens = value.max(1);
        }
        if let Some(value) = overrides.providers {
            value.apply_to(&mut self.providers);
        }
        if let Some(value) = overrides.blocks {
            self.blocks.apply_overrides(value);
        }
    }
}

trait ApplyMemoryOverrides<T> {
    fn apply_overrides(&mut self, overrides: T);
}

impl ApplyMemoryOverrides<ContextBlockBudgetsFileConfig> for ContextBlockBudgets {
    fn apply_overrides(&mut self, overrides: ContextBlockBudgetsFileConfig) {
        if let Some(value) = overrides.seed_prompt_prefix {
            self.seed_prompt_prefix.apply_overrides(value);
        }
        if let Some(value) = overrides.conversation_history_summary {
            self.conversation_history_summary.apply_overrides(value);
        }
        if let Some(value) = overrides.current_session_working_state {
            self.current_session_working_state.apply_overrides(value);
        }
        if let Some(value) = overrides.tool_schema {
            self.tool_schema.apply_overrides(value);
        }
    }
}

impl ApplyMemoryOverrides<ContextBlockBudgetFileConfig> for ContextBlockBudgetConfig {
    fn apply_overrides(&mut self, overrides: ContextBlockBudgetFileConfig) {
        if let Some(value) = overrides.max_ratio_bps {
            self.max_ratio_bps = Some(value.min(10_000));
        }
        if let Some(value) = overrides.max_tokens {
            self.max_tokens = value.map(|value| value.max(1));
        }
    }
}

impl CompactionPolicyConfig {
    fn apply_overrides(&mut self, overrides: CompactionPolicyFileConfig) {
        // Global compression is always required; accept legacy YAML keys without disabling it.
        let _ = overrides.auto_enabled;
        self.auto_enabled = true;
        if let Some(value) = overrides.trigger_ratio_bps {
            self.trigger_ratio_bps = value.clamp(1, 10_000);
        }
    }
}

impl GoalLoopConfig {
    fn apply_overrides(&mut self, overrides: GoalLoopFileConfig) {
        if let Some(value) = overrides.max_runs {
            self.max_runs = value.max(1);
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ShortTermMemoryFileConfig {
    context: Option<ContextBudgetFileConfig>,
    compaction: Option<CompactionPolicyFileConfig>,
    goal_loop: Option<GoalLoopFileConfig>,
}

impl ShortTermMemoryFileConfig {
    pub(super) fn needs_context_order_migration(&self) -> bool {
        self.context
            .as_ref()
            .and_then(|context| context.providers.as_ref())
            .is_some_and(|providers| {
                let has_stale_order = providers.order.as_ref().is_some_and(|order| {
                    order.iter().any(|id| {
                        let normalized = normalized_block_id(id);
                        normalized == "protocol" || is_legacy_removed_block(&normalized)
                    })
                });
                let missing_protocol_share = providers
                    .shares
                    .as_ref()
                    .is_some_and(|shares| !shares.contains_key("protocol"));
                has_stale_order
                    || missing_protocol_share
                    || ((providers.order.is_some()
                        || providers.shares.is_some()
                        || providers.data_blocks.is_some())
                        && providers.order_version.unwrap_or(0)
                            < crate::application::short_term_memory::ContextProvidersConfig::CURRENT_ORDER_VERSION)
            })
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextBudgetFileConfig {
    default_context_window_tokens: Option<u32>,
    blocks: Option<ContextBlockBudgetsFileConfig>,
    providers: Option<ContextProvidersFileConfig>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextBlockBudgetsFileConfig {
    seed_prompt_prefix: Option<ContextBlockBudgetFileConfig>,
    conversation_history_summary: Option<ContextBlockBudgetFileConfig>,
    current_session_working_state: Option<ContextBlockBudgetFileConfig>,
    tool_schema: Option<ContextBlockBudgetFileConfig>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextBlockBudgetFileConfig {
    #[serde(
        default,
        rename = "maxRatio",
        alias = "maxRatioBps",
        deserialize_with = "optional_ratio"
    )]
    max_ratio_bps: Option<u32>,
    #[serde(default, deserialize_with = "explicit_optional_tokens")]
    max_tokens: Option<Option<u32>>,
}

// Missing preserves the default; explicit YAML null removes only this cap.
fn explicit_optional_tokens<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<u32>>, D::Error> {
    Option::<u32>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CompactionPolicyFileConfig {
    auto_enabled: Option<bool>,
    // Accept old files without applying their global byte cap. Summary token
    // quotas now belong to each context block and determine the byte guard.
    #[serde(rename = "maxSummaryBytes")]
    _legacy_max_summary_bytes: Option<usize>,
    #[serde(
        default,
        rename = "triggerRatio",
        alias = "triggerRatioBps",
        deserialize_with = "optional_ratio"
    )]
    trigger_ratio_bps: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GoalLoopFileConfig {
    max_runs: Option<u32>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextProvidersFileConfig {
    order_version: Option<u32>,
    order: Option<Vec<String>>,
    shares: Option<std::collections::BTreeMap<String, u32>>,
    data_blocks: Option<std::collections::BTreeMap<String, ContextDataBlockFileConfig>>,
    plugin_overrides: Option<std::collections::BTreeMap<String, u32>>,
    checkpoint: Option<ContextProviderFilePolicy>,
    working: Option<ContextProviderFilePolicy>,
    history: Option<ContextProviderFilePolicy>,
    history_recent_turns: Option<usize>,
    prices: Option<crate::application::short_term_memory::ContextPriceInputs>,
    max_auxiliary_calls_per_step: Option<usize>,
}
/// Context layout files written before the Assistant rename still list the Dude
/// block ids. Keep them working as aliases instead of rewriting the user's file.
fn normalized_block_id(id: &str) -> String {
    match id {
        "dude_onboarding" => "assistant_onboarding",
        "dude_environment" => "assistant_environment",
        "dude_wakeup" => "assistant_wakeup",
        other => other,
    }
    .to_owned()
}

pub(super) const LEGACY_REMOVED_BLOCK_IDS: &[&str] = &[
    "assistant_onboarding",
    "dude_onboarding",
    "dude_environment",
    "dude_wakeup",
    "assistant_environment",
    "assistant_wakeup",
    "application_context",
    "page_context",
    "current_session_working_state",
    "long_term_memory",
    "knowledge_base",
    "conversation_history_summary",
    "current_session_checkpoint",
];

fn is_legacy_removed_block(id: &str) -> bool {
    LEGACY_REMOVED_BLOCK_IDS.contains(&id)
}

/// Build the 9-block cache-friendly message order while stripping retired/merged
/// block IDs and preserving any third-party plugin blocks from the previous layout.
pub(super) fn upgraded_context_order(current_order: &[String]) -> Vec<String> {
    let has_legacy = current_order
        .iter()
        .any(|id| is_legacy_removed_block(&normalized_block_id(id)));
    if !has_legacy
        && current_order.iter().any(|id| id == "seed_prompt_prefix")
        && current_order
            .iter()
            .any(|id| id == "current_session_history")
    {
        let mut upgraded = vec!["seed_prompt_prefix".to_owned()];
        for id in current_order {
            let normalized = normalized_block_id(id);
            if normalized != "protocol"
                && normalized != "seed_prompt_prefix"
                && !upgraded.contains(&normalized)
            {
                upgraded.push(normalized);
            }
        }
        return upgraded;
    }
    let mut upgraded =
        crate::application::short_term_memory::ContextProvidersConfig::default().order;
    for id in current_order {
        let normalized = normalized_block_id(id);
        if normalized != "protocol"
            && !is_legacy_removed_block(&normalized)
            && !upgraded.contains(&normalized)
        {
            upgraded.push(normalized);
        }
    }
    upgraded
}

/// Migrate a pre-v4 `ContextProvidersConfig` into the v4 layout (`protocol` share
/// + 9 ordered message blocks) cleanly while preserving v3 customizations and plugins.
pub(super) fn migrate_providers_to_v4(
    providers: &mut crate::application::short_term_memory::ContextProvidersConfig,
) {
    let defaults = crate::application::short_term_memory::ContextProvidersConfig::default();
    let upgraded_order = upgraded_context_order(&providers.order);
    let is_v3_compatible = !providers.order.is_empty()
        && providers
            .order
            .iter()
            .all(|id| !is_legacy_removed_block(&normalized_block_id(id)))
        && providers.order.iter().any(|id| id == "seed_prompt_prefix")
        && providers
            .order
            .iter()
            .any(|id| id == "current_session_history");

    let mut upgraded_shares = if is_v3_compatible {
        let mut preserved = std::collections::BTreeMap::new();
        let protocol_share = providers
            .shares
            .get("protocol")
            .copied()
            .filter(|v| *v > 0)
            .unwrap_or(defaults.shares["protocol"]);
        preserved.insert("protocol".to_owned(), protocol_share);
        for id in &upgraded_order {
            if let Some(&share) = providers.shares.get(id).filter(|v| **v > 0) {
                preserved.insert(id.clone(), share);
            } else if let Some(&default_share) = defaults.shares.get(id) {
                preserved.insert(id.clone(), default_share);
            } else {
                preserved.insert(id.clone(), 1);
            }
        }
        preserved
    } else {
        let mut reset = defaults.shares.clone();
        for id in &upgraded_order {
            if !reset.contains_key(id) {
                let share = providers
                    .shares
                    .get(id)
                    .copied()
                    .filter(|v| *v > 0)
                    .unwrap_or(1)
                    .min(1000);
                if let Some(history) = reset.get_mut("current_session_history") {
                    let deducted = share.min(history.saturating_sub(1));
                    *history -= deducted;
                    reset.insert(id.clone(), deducted.max(1));
                }
            }
        }
        reset
    };

    let mut total: u32 = upgraded_shares.values().sum();
    if total > 10_000 {
        let mut excess = total - 10_000;
        if let Some(history) = upgraded_shares.get_mut("current_session_history") {
            let take = excess.min(history.saturating_sub(1));
            *history -= take;
            excess -= take;
        }
        if excess > 0 {
            let mut keys: Vec<String> = upgraded_shares.keys().cloned().collect();
            keys.sort();
            for id in keys {
                if id == "protocol" || id == "seed_prompt_prefix" {
                    continue;
                }
                if let Some(val) = upgraded_shares.get_mut(&id) {
                    let take = excess.min(val.saturating_sub(1));
                    *val -= take;
                    excess -= take;
                    if excess == 0 {
                        break;
                    }
                }
            }
        }
        total = upgraded_shares.values().sum();
    }
    if total < 10_000
        && !is_v3_compatible
        && let Some(history) = upgraded_shares.get_mut("current_session_history")
    {
        *history += 10_000 - total;
    }

    let mut upgraded_data_blocks = defaults.data_blocks.clone();
    for (id, cfg) in &providers.data_blocks {
        let normalized = normalized_block_id(id);
        if !is_legacy_removed_block(&normalized) && !upgraded_data_blocks.contains_key(&normalized)
        {
            upgraded_data_blocks.insert(normalized, cfg.clone());
        }
    }

    providers.order = upgraded_order;
    providers.shares = upgraded_shares;
    providers.data_blocks = upgraded_data_blocks;
    providers.checkpoint = defaults.checkpoint;
    providers.working = defaults.working;
}

impl ContextProvidersFileConfig {
    fn apply_to(self, config: &mut crate::application::short_term_memory::ContextProvidersConfig) {
        let legacy_version = self.order_version.unwrap_or(0)
            < crate::application::short_term_memory::ContextProvidersConfig::CURRENT_ORDER_VERSION;
        let has_stale_order = self.order.as_ref().is_some_and(|order| {
            order.iter().any(|id| {
                let normalized = normalized_block_id(id);
                normalized == "protocol" || is_legacy_removed_block(&normalized)
            })
        });
        let missing_protocol_share = self
            .shares
            .as_ref()
            .is_some_and(|shares| !shares.contains_key("protocol"));
        let needs_upgrade = legacy_version || has_stale_order || missing_protocol_share;
        if let Some(blocks) = self.data_blocks {
            for (id, value) in blocks {
                let id = normalized_block_id(&id);
                if legacy_version && is_legacy_removed_block(&id) {
                    continue;
                }
                let mut block = config
                    .data_blocks
                    .get(&id)
                    .cloned()
                    .unwrap_or(crate::application::short_term_memory::ContextDataBlockConfig {
                        // New plugin blocks must declare a positive cap; never inherit
                        // an unrelated block's policy through map iteration order.
                        max_tokens: Some(0),
                        policy: crate::application::short_term_memory::ContextProviderPolicy {
                            strategy: crate::application::short_term_memory::ContextReductionStrategy::Keep,
                            trigger_ratio_bps: 10_000,
                            target_ratio_bps: 8_000,
                            min_gain_tokens: 1,
                        },
                    });
                if let Some(cap) = value.max_tokens {
                    block.max_tokens = cap;
                }
                value.policy.apply_to(&mut block.policy);
                config.data_blocks.insert(id, block);
            }
        }
        if let Some(shares) = self.shares {
            if !legacy_version || self.order_version == Some(3) {
                config.shares = shares
                    .into_iter()
                    .map(|(id, share)| (normalized_block_id(&id), share))
                    .collect();
            } else {
                for (id, share) in shares {
                    let normalized = normalized_block_id(&id);
                    if !is_legacy_removed_block(&normalized)
                        && !config.shares.contains_key(&normalized)
                    {
                        config.shares.insert(normalized, share);
                    }
                }
            }
        }
        if let Some(order) = self.order {
            let mapped = order
                .into_iter()
                .map(|id| normalized_block_id(&id))
                .collect::<Vec<_>>();
            config.order = if needs_upgrade {
                upgraded_context_order(&mapped)
            } else {
                mapped
            };
        }
        if let Some(overrides) = self.plugin_overrides {
            config.plugin_overrides = overrides
                .into_iter()
                .map(|(id, cap)| (normalized_block_id(&id), cap))
                .collect();
        }
        if let Some(policy) = self.checkpoint {
            policy.apply_to(&mut config.checkpoint);
        }
        if let Some(policy) = self.working {
            policy.apply_to(&mut config.working);
        }
        if let Some(policy) = self.history {
            policy.apply_to(&mut config.history);
        }
        if let Some(turns) = self.history_recent_turns {
            config.history_recent_turns = turns;
        }
        if let Some(prices) = self.prices {
            config.prices = prices;
        }
        if let Some(calls) = self.max_auxiliary_calls_per_step {
            config.max_auxiliary_calls_per_step = calls;
        }
        if needs_upgrade {
            migrate_providers_to_v4(config);
        }
    }
}
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ContextDataBlockFileConfig {
    #[serde(default, deserialize_with = "explicit_optional_tokens")]
    max_tokens: Option<Option<u32>>,
    #[serde(flatten)]
    policy: ContextProviderFilePolicy,
}
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ContextProviderFilePolicy {
    strategy: Option<crate::application::short_term_memory::ContextReductionStrategy>,
    #[serde(
        default,
        rename = "triggerRatio",
        alias = "triggerRatioBps",
        deserialize_with = "optional_ratio"
    )]
    trigger_ratio_bps: Option<u32>,
    #[serde(
        default,
        rename = "targetRatio",
        alias = "targetRatioBps",
        deserialize_with = "optional_ratio"
    )]
    target_ratio_bps: Option<u32>,
    min_gain_tokens: Option<usize>,
}
impl ContextProviderFilePolicy {
    fn apply_to(self, config: &mut crate::application::short_term_memory::ContextProviderPolicy) {
        if let Some(strategy) = self.strategy {
            config.strategy = strategy;
        }
        if let Some(trigger) = self.trigger_ratio_bps {
            config.trigger_ratio_bps = trigger.min(10_000);
        }
        if let Some(target) = self.target_ratio_bps {
            config.target_ratio_bps = target.min(10_000);
        }
        if let Some(gain) = self.min_gain_tokens {
            config.min_gain_tokens = gain;
        }
    }
}
