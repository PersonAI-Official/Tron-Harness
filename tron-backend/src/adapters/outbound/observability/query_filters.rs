//! List filters expressed as the Framework's structured record query.
use super::*;
use eliteforge_agent_core::{TelemetryRecordQuery, TelemetryTracePredicate as P};

const ACTIVE: &str = "tron.operation.active";
const OUTCOME: &str = "agent.operation.outcome";
/// Outcome values the former SQL CASE classified before its error branch.
const SETTLED: &[&str] = &[
    "unknown",
    "cancelled",
    "waiting",
    "awaiting_input",
    "interrupted",
    "step_limit",
    "tool_call_limit",
];
/// Streaming requests are excluded from page lists.

fn attr(key: &str, value: &str) -> P {
    P::Attribute {
        key: key.into(),
        value: value.into(),
    }
}
fn outcome(values: &[&str]) -> P {
    P::Any(values.iter().map(|v| attr(OUTCOME, v)).collect())
}
/// Predicate for records whose Tron status equals `status`, mirroring the
/// former SQL CASE. Traces expose completion and abandonment; spans do not.
/// `None` marks a status Tron cannot classify.
pub(super) fn status_predicate(status: &str, trace: bool) -> Option<P> {
    let running = if trace {
        P::Any(vec![P::HasEnded(false), attr(ACTIVE, "true")])
    } else {
        attr(ACTIVE, "true")
    };
    // Every later branch excludes running and, for traces, abandoned records.
    let mut branches = vec![P::Not(Box::new(running.clone()))];
    if trace {
        branches.push(P::Not(Box::new(P::Abandoned(true))));
    }
    let classified = |more: Vec<P>| P::All(branches.iter().cloned().chain(more).collect());
    match status {
        "Running" => Some(running),
        "Unknown" => Some(classified(vec![if trace {
            P::Any(vec![P::Abandoned(true), attr(OUTCOME, "unknown")])
        } else {
            attr(OUTCOME, "unknown")
        }])),
        "Cancelled" => Some(classified(vec![attr(OUTCOME, "cancelled")])),
        "Waiting" => Some(classified(vec![outcome(&["waiting", "awaiting_input"])])),
        "Interrupted" => Some(classified(vec![outcome(&[
            "interrupted",
            "step_limit",
            "tool_call_limit",
        ])])),
        "Error" => Some(classified(vec![
            P::Not(Box::new(outcome(SETTLED))),
            P::Any(vec![attr(OUTCOME, "error"), P::StatusCode(2)]),
        ])),
        "Completed" => {
            let mut classified_outcomes = SETTLED.to_vec();
            classified_outcomes.push("error");
            Some(classified(vec![
                P::Not(Box::new(outcome(&classified_outcomes))),
                P::Not(Box::new(P::StatusCode(2))),
            ]))
        }
        _ => None,
    }
}

/// Attribute equalities shared by trace and execution-root queries: workspace,
/// session and agent scopes.
fn scope_attributes(
    workspace: &str,
    session: Option<&str>,
    agent: Option<&str>,
) -> Vec<(String, String)> {
    [
        (
            "tron.workspace.code",
            Some(workspace).filter(|w| !w.is_empty()),
        ),
        ("tron.session.code", session),
        ("tron.agent.code", agent),
    ]
    .into_iter()
    .filter_map(|(key, value)| value.map(|value| (key.to_owned(), value.to_owned())))
    .collect()
}

/// Shared list filters as a structured record query: scopes, trace, span
/// containment, status, keyword, ordering and paging. `trace` selects trace
/// status semantics; `attributes` extend the scope.
pub(super) fn record_query(
    q: &TraceQuery,
    trace: bool,
    attributes: Vec<(String, String)>,
) -> Result<TelemetryRecordQuery, ObservabilityError> {
    let predicate = match q.filters.status.as_deref() {
        Some(status) => {
            Some(status_predicate(status, trace).ok_or(ObservabilityError::InvalidQuery)?)
        }
        None => None,
    };
    let mut scope = scope_attributes(
        &q.workspace_code,
        q.session_code.as_deref(),
        q.filters.agent_code.as_deref(),
    );
    scope.extend(attributes);
    Ok(TelemetryRecordQuery {
        trace_id: q.trace_id.clone(),
        attributes: scope,
        excluded: Vec::new(),
        predicate,
        keyword: (!q.filters.keyword.is_empty()).then(|| q.filters.keyword.clone()),
        keyword_aliases: q.filters.keyword_aliases.clone(),
        contains_span: q.filters.span_id.clone(),
        sorts: list_query::sorts(q),
        offset: q.current.saturating_sub(1) * q.size,
        limit: q.size,
        now: now(),
    })
}

impl TelemetryProjection {
    pub(super) fn trace_agent_options(
        &self,
        workspace: &str,
    ) -> Result<Vec<TraceAgentOption>, ObservabilityError> {
        let mut codes = blocking(self.store.distinct_span_attributes(
            agent_roots(),
            "tron.agent.code",
            TelemetryRecordQuery {
                attributes: scope_attributes(workspace, None, None),
                ..Default::default()
            },
        ))
        .map_err(failure)?;
        codes.sort();
        Ok(codes
            .into_iter()
            .filter(|code| !code.is_empty())
            .map(|code| TraceAgentOption {
                name: code.clone(),
                code,
            })
            .collect())
    }
}
