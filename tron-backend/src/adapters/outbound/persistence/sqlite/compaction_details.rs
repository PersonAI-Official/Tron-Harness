//! Read only report metadata for the requested history steps, never full prompts.
use crate::application::{
    agent::FrameworkHost,
    short_term_memory::{CompactionBlock, compaction_blocks, snapshot_blobs},
};
use eliteforge_agent_core as fw;
use std::collections::BTreeMap;

/// Compaction reports of the finished maintenance steps in `steps`, keyed by
/// step id. The assembler report of a step lives in the step's `detail` when
/// the loop records it there; otherwise it is the context snapshot Tron took
/// inside the step's execution window.
pub(crate) async fn read_compaction_details(
    host: &FrameworkHost,
    session: &str,
    steps: &[fw::HistoryStep],
) -> Result<BTreeMap<String, Vec<CompactionBlock>>, fw::StateError> {
    let mut result = BTreeMap::new();
    let mut by_window = Vec::new();
    for step in steps
        .iter()
        .filter(|step| step.name == fw::CONTEXT_COMPACTION_STEP && step.finished_at_ms.is_some())
    {
        match step.detail.as_ref().and_then(|detail| detail.get("contextReport")) {
            Some(report) => {
                result.insert(step.id.clone(), compaction_blocks(&parse_report(report)?));
            }
            None => by_window.push(step),
        }
    }
    if by_window.is_empty() {
        return Ok(result);
    }
    let run_ids: Vec<String> = by_window.iter().map(|step| step.run_id.to_string()).collect();
    let db = host.shared_database().await?;
    let snapshots = snapshot_blobs::run_snapshots(&db, session, &run_ids).await?;
    for step in by_window {
        let started = i64::try_from(step.started_at_ms).unwrap_or(i64::MAX);
        let finished = i64::try_from(step.finished_at_ms.unwrap_or(step.started_at_ms)).unwrap_or(i64::MAX);
        let Some(snapshot) = snapshots.iter().rev().find(|snapshot| {
            snapshot.run_id == step.run_id.to_string()
                && snapshot.created_at_ms >= started
                && snapshot.created_at_ms <= finished
        }) else {
            continue;
        };
        result.insert(step.id.clone(), compaction_blocks(&parse_report(&snapshot.payload["contextReport"])?));
    }
    Ok(result)
}

fn parse_report(report: &serde_json::Value) -> Result<fw::ContextAssemblyReport, fw::StateError> {
    serde_json::from_value(report.clone()).map_err(|error| fw::StateError::Backend(error.to_string()))
}
