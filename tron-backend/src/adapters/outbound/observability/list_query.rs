//! List queries read precomputed counters; full span payloads belong to detail reads.
use super::*;
use eliteforge_agent_core::TelemetryRecordSort;

/// Requested ordering as the store's structured sorts. Ties stay ordered by
/// recency, as the former trailing `started_at DESC` did.
pub(super) fn sorts(q: &TraceQuery) -> Vec<TelemetryRecordSort> {
    let mut sorts: Vec<TelemetryRecordSort> = if q.sorts.is_empty() {
        vec![sort(q.sort_by, q.sort_direction)]
    } else {
        q.sorts.iter().map(|s| sort(s.field, s.direction)).collect()
    };
    if !sorts
        .iter()
        .any(|sort| matches!(sort, TelemetryRecordSort::StartedAt(_)))
    {
        sorts.push(TelemetryRecordSort::StartedAt(true));
    }
    sorts
}

fn sort(field: TraceSortField, direction: TraceSortDirection) -> TelemetryRecordSort {
    let descending = matches!(direction, TraceSortDirection::Desc);
    match field {
        TraceSortField::StartedAt => TelemetryRecordSort::StartedAt(descending),
        TraceSortField::Duration => TelemetryRecordSort::Duration(descending),
        TraceSortField::Spans => TelemetryRecordSort::SpanCount(descending),
        TraceSortField::Tokens => TelemetryRecordSort::Tokens(descending),
        TraceSortField::Errors => TelemetryRecordSort::Errors(descending),
    }
}
