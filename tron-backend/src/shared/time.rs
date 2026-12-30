use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::Tz;

pub const DEFAULT_TIME_ZONE: &str = "Asia/Shanghai";

pub fn current_timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn current_timestamp_seconds() -> i64 {
    Utc::now().timestamp()
}

pub fn timestamp_to_millis(value: &str) -> i64 {
    DateTime::parse_from_rfc3339(value)
        .map(|timestamp| timestamp.timestamp_millis())
        .unwrap_or_else(|_| Utc::now().timestamp_millis())
}

pub fn timestamp_from_millis(value: i64) -> String {
    Utc.timestamp_millis_opt(value)
        .single()
        .unwrap_or_else(Utc::now)
        .to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn option_timestamp_to_millis(value: Option<&str>) -> Option<i64> {
    value.map(timestamp_to_millis)
}

pub fn option_timestamp_from_millis(value: Option<i64>) -> Option<String> {
    value.map(timestamp_from_millis)
}

pub fn parse_time_zone(raw: &str) -> Option<Tz> {
    raw.trim().parse::<Tz>().ok()
}

pub fn format_datetime_in_time_zone(utc: DateTime<Utc>, tz_name: &str) -> String {
    let tz = parse_time_zone(tz_name).unwrap_or(chrono_tz::Asia::Shanghai);
    let local = utc.with_timezone(&tz);
    format!(
        "{} ({})",
        local.to_rfc3339_opts(SecondsFormat::Secs, false),
        local.format("%A")
    )
}

pub fn format_rfc3339_in_time_zone(value: &str, tz_name: &str) -> String {
    let utc = DateTime::parse_from_rfc3339(value)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    format_datetime_in_time_zone(utc, tz_name)
}

pub fn format_millis_in_time_zone(ms: i64, tz_name: &str) -> Option<String> {
    Utc.timestamp_millis_opt(ms)
        .single()
        .map(|utc| format_datetime_in_time_zone(utc, tz_name))
}
