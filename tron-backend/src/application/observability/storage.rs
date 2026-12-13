//! Tron retention policy and read-model contracts; persistence uses Framework telemetry ports.
use super::{ObservabilityError, TraceRepository};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const TRACE_RETENTION_DAYS: i64 = 1;
pub const METRIC_RETENTION_DAYS: i64 = 1;
pub const MAX_TRACE_RECORDS: usize = 500_000;
pub const MAX_TELEMETRY_DISK_MB: u64 = 512;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObservabilitySettings {
    #[serde(default)]
    pub traces_enabled: bool,
    #[serde(default)]
    pub metrics_enabled: bool,
    #[serde(default = "default_trace_retention_days")]
    pub trace_retention_days: u32,
    #[serde(default = "default_metric_retention_days")]
    pub metric_retention_days: u32,
    #[serde(default = "default_max_trace_records")]
    pub max_trace_records: usize,
    #[serde(default = "default_max_disk_mb")]
    pub max_disk_mb: u64,
}

fn default_trace_retention_days() -> u32 {
    TRACE_RETENTION_DAYS as u32
}

fn default_metric_retention_days() -> u32 {
    METRIC_RETENTION_DAYS as u32
}

fn default_max_trace_records() -> usize {
    MAX_TRACE_RECORDS
}

fn default_max_disk_mb() -> u64 {
    MAX_TELEMETRY_DISK_MB
}

impl Default for ObservabilitySettings {
    fn default() -> Self {
        Self {
            traces_enabled: false,
            metrics_enabled: false,
            trace_retention_days: default_trace_retention_days(),
            metric_retention_days: default_metric_retention_days(),
            max_trace_records: default_max_trace_records(),
            max_disk_mb: default_max_disk_mb(),
        }
    }
}

impl ObservabilitySettings {
    pub fn validate(&self) -> Result<(), ObservabilityError> {
        if !(1..=365).contains(&self.trace_retention_days)
            || !(1..=365).contains(&self.metric_retention_days)
            || !(100..=500_000).contains(&self.max_trace_records)
            || !(16..=102_400).contains(&self.max_disk_mb)
        {
            return Err(ObservabilityError::InvalidQuery);
        }
        Ok(())
    }

    pub fn to_retention(&self) -> eliteforge_agent_core::TelemetryRetention {
        eliteforge_agent_core::TelemetryRetention {
            trace_max_age: std::time::Duration::from_secs(
                u64::from(self.trace_retention_days) * 86_400,
            ),
            metric_max_age: std::time::Duration::from_secs(
                u64::from(self.metric_retention_days) * 86_400,
            ),
            max_completed_traces: Some(self.max_trace_records),
            max_bytes: Some(self.max_disk_mb.saturating_mul(1024 * 1024)),
        }
    }
}

#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ObservabilitySettingsSnapshot {
    #[serde(flatten)]
    pub settings: ObservabilitySettings,
    pub telemetry_db_bytes: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetricPoint {
    pub point_id: String,
    pub name: String,
    pub description: String,
    pub unit: String,
    pub kind: String,
    pub temporality: i32,
    pub monotonic: bool,
    pub timestamp: i64,
    pub resource: BTreeMap<String, String>,
    pub scope: String,
    pub data: serde_json::Value,
}
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetricPage {
    pub current: usize,
    pub size: usize,
    pub total: usize,
    pub records: Vec<MetricPoint>,
}
#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeMetrics {
    pub cpu_percent: Option<f64>,
    pub memory_bytes: Option<u64>,
    pub sampled_at: Option<i64>,
    pub metric_point_count: usize,
}
pub trait ObservabilityRepository: TraceRepository + super::DashboardRepository {
    fn metric_points(
        &self,
        name: Option<String>,
        current: usize,
        size: usize,
    ) -> Result<MetricPage, ObservabilityError>;
    fn scoped_metric_points(
        &self,
        workspace: Option<String>,
        name: Option<String>,
        current: usize,
        size: usize,
    ) -> Result<MetricPage, ObservabilityError>;
    fn runtime_metrics(&self) -> Result<RuntimeMetrics, ObservabilityError>;
}

#[derive(Clone, Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CollectorConnection {
    pub endpoint: String,
    pub authorization: String,
    pub trace_retention_days: i64,
    pub metric_retention_days: i64,
    pub max_trace_records: usize,
}
