//! Tron scope checks, business state and display projections over Framework stores.
mod compaction_details;
mod context_assembly;
pub(crate) use compaction_details::{CompactionBlock, compaction_blocks};
mod block_metadata;
pub(crate) use block_metadata::{
    context_block_catalog, host_block_text_keys, native_context_block_metadata,
};
pub use context_assembly::{SavedContextAssembly, context_assembly_error_descriptor};
mod assembler;
mod config;
mod dto;
mod native_service;
mod provider_config;
mod redaction;
mod snapshot_blobs;
mod tool_catalog_updates;
pub use config::{
    CompactionPolicyConfig, ContextBlockBudgetConfig, ContextBlockBudgets, ContextBudgetConfig,
    GoalLoopConfig, ModelContextBudgetPlan, ShortTermMemoryConfig,
};
pub use dto::{
    ContextBudgetBreakdown, GoalSessionCommand, PreparedContextSources, PreparedModelContext,
    ReplaceTodosCommand, SetGoalCommand, TodoUpdateItem, UpdateGoalCommand,
};
pub use native_service::ShortTermMemoryService;
pub use provider_config::{
    ContextDataBlockConfig, ContextPriceInputs, ContextProviderPolicy, ContextProvidersConfig,
    ContextReductionStrategy,
};
pub(crate) use redaction::redact_sensitive_text;

pub(crate) use assembler::{
    active_pending_todos, estimate_messages_tokens, render_active_goal, render_active_todos,
};

/// Deterministic token ceiling for the inline summary prepended to `current_session_history`.
pub(crate) fn inline_history_summary_tokens(effective_input_budget: usize) -> usize {
    (effective_input_budget / 20)
        .clamp(512, 4_000)
        .min((effective_input_budget / 4).max(256))
}
