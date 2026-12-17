//! Tron projection of Framework telemetry records. No transport or physical storage.
mod dashboard;
pub mod disk_usage;
mod list_query;
pub mod logs;
mod query_filters;
mod statistics;
mod triggers;
use crate::adapters::outbound::persistence::sqlite::framework_storage::blocking;
use crate::application::observability::*;
use eliteforge_agent_core::{
    TelemetryRollup, TelemetryRootSpanSelector, TelemetrySpan, TelemetryStore, TelemetryTrace,
    TelemetryTraceFilter,
};
use std::{collections::BTreeMap, sync::Arc};
pub struct TelemetryProjection {
    pub store: Arc<dyn TelemetryStore>,
    pub instance_id: String,
}
fn failure(_: impl std::fmt::Display) -> ObservabilityError {
    ObservabilityError::Storage
}
/// The trace list is the agent execution list: every trace registered by an
/// agent run carries `tron.trace.agent=true`.
fn filter(q: &TraceQuery) -> TelemetryTraceFilter {
    let mut attributes = BTreeMap::from([("tron.trace.agent".to_owned(), "true".to_owned())]);
    if !q.workspace_code.is_empty() {
        attributes.insert("tron.workspace.code".into(), q.workspace_code.clone());
    }
    if let Some(session) = &q.session_code {
        attributes.insert("tron.session.code".into(), session.clone());
    }
    TelemetryTraceFilter {
        trace_id: q.trace_id.clone(),
        attributes,
    }
}
/// Execution roots listed as agent entries: a session run or an assistant
/// execution, except a session run nested under an assistant execution of the
/// same trace.
fn agent_roots() -> TelemetryRootSpanSelector {
    TelemetryRootSpanSelector {
        names: vec!["tron.session.run".into(), "tron.assistant.execute".into()],
        excluded_parents: vec![("tron.session.run".into(), "tron.assistant.execute".into())],
    }
}
fn status(attrs: &BTreeMap<String, String>, code: i32) -> String {
    if attrs
        .get("tron.operation.active")
        .is_some_and(|v| v == "true")
    {
        return "Running".into();
    }
    match attrs.get("agent.operation.outcome").map(String::as_str) {
        Some("unknown") => "Unknown",
        Some("cancelled") => "Cancelled",
        Some("waiting" | "awaiting_input") => "Waiting",
        Some("interrupted" | "step_limit" | "tool_call_limit") => "Interrupted",
        Some("error") => "Error",
        _ if code == 2 => "Error",
        _ => "Completed",
    }
    .into()
}
fn trace_status(t: &TelemetryTrace) -> String {
    if t.ended_at.is_none()
        || t.attributes
            .get("tron.operation.active")
            .is_some_and(|v| v == "true")
    {
        "Running".into()
    } else if t.abandoned {
        "Unknown".into()
    } else {
        status(&t.attributes, t.status_code)
    }
}
fn span(mut s: TelemetrySpan) -> TraceSpan {
    if s.status_code == 2
        && let Some(message) = s
            .data
            .pointer("/span/status/message")
            .and_then(serde_json::Value::as_str)
        && !message.trim().is_empty()
    {
        s.attributes.insert(
            "otel.status.description".into(),
            crate::application::short_term_memory::redact_sensitive_text(message),
        );
    }
    if s.name == "db.sqlite.business" {
        if let Some(file) = s.attributes.get("code.file.path") {
            let module = file
                .split("/sqlite/")
                .last()
                .unwrap_or(file)
                .trim_end_matches(".rs")
                .trim_end_matches(".inc");
            s.name = format!(
                "db.sqlite.{module}:{}",
                s.attributes
                    .get("code.line.number")
                    .map(String::as_str)
                    .unwrap_or("?")
            );
        }
    }
    TraceSpan {
        span_id: s.span_id,
        parent_span_id: s.parent_span_id,
        name: s.name,
        started_at: s.started_at,
        duration_ms: s
            .data
            .get("durationMs")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or((s.ended_at - s.started_at).max(0) as f64),
        status: status(&s.attributes, s.status_code),
        attributes: s.attributes,
        events: s
            .events
            .into_iter()
            .map(|e| SpanEvent {
                name: e.name,
                timestamp: e.timestamp,
                attributes: e.attributes,
            })
            .collect(),
        links: s
            .links
            .into_iter()
            .map(|l| SpanLink {
                trace_id: l.trace_id,
                span_id: l.span_id,
            })
            .collect(),
    }
}
/// Execution root fields a summary reads: `(name, span id, attributes)`.
type Root<'a> = (&'a str, &'a str, &'a BTreeMap<String, String>);
/// Trace summary from its execution root and precomputed counters. The trigger
/// is the root's URL path, else its name; `at` ends unfinished traces.
fn record(
    t: TelemetryTrace,
    root: Option<Root<'_>>,
    rollup: &TelemetryRollup,
    at: i64,
) -> TraceSummary {
    let attr = |key: &str| t.attributes.get(key).cloned().unwrap_or_default();
    TraceSummary {
        trigger: root
            .map(|(name, _, attributes)| {
                attributes
                    .get("url.path")
                    .cloned()
                    .unwrap_or_else(|| name.to_owned())
            })
            .unwrap_or_default(),
        root_span_id: root.map(|(_, span_id, _)| span_id.to_owned()),
        workspace_code: attr("tron.workspace.code"),
        trace_id: t.trace_id.clone(),
        session_code: attr("tron.session.code"),
        session_name: None,
        run_code: attr("tron.run.code"),
        agent_code: attr("tron.agent.code"),
        started_at: t.started_at,
        ended_at: t.ended_at,
        duration_ms: (t.ended_at.unwrap_or(at) - t.started_at).max(0) as f64,
        status: trace_status(&t),
        span_count: rollup.span_count,
        error_count: rollup.error_count,
        model_count: rollup.model_count,
        tool_count: rollup.tool_count,
        input_tokens: rollup.input_tokens,
        cached_input_tokens: rollup.cached_input_tokens,
        output_tokens: rollup.output_tokens,
    }
}
/// Summary of one loaded trace: the page root, else the parentless span, with
/// counters computed from every loaded span.
fn summary(t: TelemetryTrace, spans: &[TraceSpan]) -> TraceSummary {
    let root = spans
        .iter()
        .find(|s| s.name.starts_with("page "))
        .or_else(|| spans.iter().find(|s| s.parent_span_id.is_none()));
    let mut rollup = TelemetryRollup::default();
    for s in spans {
        if s.name == "tron.session.run" {
            continue;
        }
        rollup.span_count += 1;
        rollup.error_count += usize::from(s.status == "Error");
        if s.name == "agent.model" {
            rollup.model_count += 1;
            let usage = |key: &str| {
                s.attributes
                    .get(key)
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0)
            };
            rollup.input_tokens += usage("gen_ai.usage.input_tokens");
            rollup.output_tokens += usage("gen_ai.usage.output_tokens");
            rollup.cached_input_tokens += usage("gen_ai.usage.cached_input_tokens");
        }
        rollup.tool_count += usize::from(s.name == "agent.tool");
    }
    record(
        t,
        root.map(|s| (s.name.as_str(), s.span_id.as_str(), &s.attributes)),
        &rollup,
        now(),
    )
}
pub(crate) fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

impl TraceRepository for TelemetryProjection {
    fn agent_options(&self, workspace: &str) -> Result<Vec<TraceAgentOption>, ObservabilityError> {
        self.trace_agent_options(workspace)
    }
    fn query(&self, q: &TraceQuery) -> Result<TracePage, ObservabilityError> {
        self.agent_triggers(q)
    }
    fn detail(&self, workspace: &str, id: &str) -> Result<TraceDetail, ObservabilityError> {
        // Keep inspection reads off the telemetry export connection. Decode large
        // payloads after releasing the store so other queries can proceed.
        let attributes = (!workspace.is_empty())
            .then(|| ("tron.workspace.code".to_owned(), workspace.to_owned()))
            .into_iter()
            .collect();
        let trace = blocking(self.store.query_traces(
            TelemetryTraceFilter {
                trace_id: Some(id.to_owned()),
                attributes,
            },
            0,
            1,
        ))
        .map_err(failure)?
        .records
        .into_iter()
        .next()
        .ok_or(ObservabilityError::NotFound)?;
        let mut spans = blocking(self.store.spans(id.to_owned()))
            .map_err(failure)?
            .into_iter()
            .map(span)
            .collect::<Vec<_>>();
        spans.sort_by(|a, b| {
            a.started_at
                .cmp(&b.started_at)
                .then_with(|| a.span_id.cmp(&b.span_id))
        });
        Ok(TraceDetail {
            trace: summary(trace, &spans),
            spans,
        })
    }

    fn metrics(&self, q: &TraceQuery) -> Result<TraceMetrics, ObservabilityError> {
        let (stats, sums) = self.statistics(q, None)?;
        Ok(TraceMetrics {
            trace_count: stats.total,
            failed_trace_count: *stats.classified.get("error").unwrap_or(&0),
            input_tokens: *sums.get("gen_ai.usage.input_tokens").unwrap_or(&0),
            output_tokens: *sums.get("gen_ai.usage.output_tokens").unwrap_or(&0),
            average_duration_ms: stats.average_duration_ms,
            p95_duration_ms: stats.p95_duration_ms,
        })
    }
}
impl ObservabilityRepository for TelemetryProjection {
    fn metric_points(
        &self,
        name: Option<String>,
        current: usize,
        size: usize,
    ) -> Result<MetricPage, ObservabilityError> {
        if current == 0 || current > 1_000_000 || !(1..=100).contains(&size) {
            return Err(ObservabilityError::InvalidQuery);
        }
        blocking(async {
            let page = self
                .store
                .metric_points(name.into(), (current - 1) * size, size)
                .await
                .map_err(failure)?;
            let records = page
                .records
                .into_iter()
                .map(|p| {
                    serde_json::from_value(serde_json::to_value(p).map_err(failure)?)
                        .map_err(failure)
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok(MetricPage {
                current,
                size,
                total: page.total,
                records,
            })
        })
    }
    fn scoped_metric_points(
        &self,
        workspace: Option<String>,
        name: Option<String>,
        current: usize,
        size: usize,
    ) -> Result<MetricPage, ObservabilityError> {
        if current == 0 || current > 1_000_000 || !(1..=100).contains(&size) {
            return Err(ObservabilityError::InvalidQuery);
        }
        let attributes = workspace
            .filter(|c| !c.is_empty())
            .map(|w| BTreeMap::from([("tron.workspace.code".into(), w)]))
            .unwrap_or_default();
        let page = blocking(self.store.metric_points(
            eliteforge_agent_core::TelemetryMetricFilter { name, attributes },
            (current - 1) * size,
            size,
        ))
        .map_err(failure)?;
        let records = page
            .records
            .into_iter()
            .map(|p| {
                serde_json::from_value(serde_json::to_value(p).map_err(failure)?).map_err(failure)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(MetricPage {
            current,
            size,
            total: page.total,
            records,
        })
    }

    fn runtime_metrics(&self) -> Result<RuntimeMetrics, ObservabilityError> {
        blocking(async {
            let resource = BTreeMap::from([
                ("service.instance.id".into(), self.instance_id.clone()),
                ("process.pid".into(), std::process::id().to_string()),
            ]);
            let cpu = self
                .store
                .latest_metric("process.cpu.utilization".into(), resource.clone())
                .await
                .map_err(failure)?;
            let memory = self
                .store
                .latest_metric("process.memory.usage".into(), resource)
                .await
                .map_err(failure)?;
            let value = |p: &eliteforge_agent_core::TelemetryMetricPoint| {
                p.data.get("asDouble").and_then(|v| v.as_f64()).or_else(|| {
                    p.data
                        .get("asInt")
                        .and_then(|v| v.as_str()?.parse::<f64>().ok())
                })
            };
            Ok(RuntimeMetrics {
                cpu_percent: cpu.as_ref().and_then(value).map(|v| v * 100.),
                memory_bytes: memory.as_ref().and_then(value).map(|v| v.max(0.) as u64),
                sampled_at: cpu
                    .as_ref()
                    .map(|p| p.timestamp)
                    .or(memory.as_ref().map(|p| p.timestamp)),
                metric_point_count: self
                    .store
                    .metric_points(None.into(), 0, 1)
                    .await
                    .map_err(failure)?
                    .total,
            })
        })
    }
}
