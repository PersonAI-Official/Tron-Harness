//! Agent entries are execution spans, not the last agent attached to a trace.
use super::*;

impl TelemetryProjection {
    pub(super) fn agent_triggers(&self, q: &TraceQuery) -> Result<TracePage, ObservabilityError> {
        // Status, keyword and span containment read the execution root itself;
        // counters are precomputed over its subtree.
        let query = query_filters::record_query(q, false, Vec::new())?;
        let at = query.now;
        let page = blocking(self.store.query_root_spans(agent_roots(), query)).map_err(failure)?;
        let records = page
            .records
            .into_iter()
            .map(|r| {
                let root = r.span;
                let running = root
                    .attributes
                    .get("tron.operation.active")
                    .is_some_and(|v| v == "true");
                let root_span_id = Some(root.span_id.clone());
                let assistant = (root.name == "tron.assistant.execute")
                    .then(|| root.attributes.get("tron.assistant.code").cloned())
                    .flatten();
                let mut record = record(
                    TelemetryTrace {
                        trace_id: root.trace_id,
                        started_at: root.started_at,
                        ended_at: if running { None } else { Some(root.ended_at) },
                        status_code: root.status_code,
                        attributes: root.attributes,
                        abandoned: false,
                    },
                    None,
                    &r.rollup,
                    at,
                );
                record.root_span_id = root_span_id;
                // An assistant execution is listed by its assistant, not its agent.
                record.trigger = assistant.unwrap_or_else(|| record.agent_code.clone());
                record
            })
            .collect();
        Ok(TracePage {
            agent_options: Vec::new(),
            current: q.current,
            size: q.size,
            total: page.total,
            records,
        })
    }
}
