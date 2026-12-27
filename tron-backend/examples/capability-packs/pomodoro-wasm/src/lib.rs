//! 番茄专注工作台 — Tier 2b `wasm32-wasip2` capability package backend.
//!
//! Build: `cargo build --target wasm32-wasip2 --release` (run from this crate's
//! directory) and copy `target/wasm32-wasip2/release/pomodoro_wasm.wasm` to
//! `../pages/wasm/pomodoro.wasm`.
//!
//! Four sandboxed tools share one in-memory pomodoro state machine. The host
//! keeps the wasmtime store alive between calls, so the state below survives
//! across tool invocations for as long as the active capability instance is
//! loaded. Completed phases are accounted lazily from the wall clock on every
//! call (`tick`), so `pomodoro_status` reflects elapsed time even when nobody
//! is watching. The guest needs no host imports at all: no network, storage or
//! credentials are used.

#[cfg(target_arch = "wasm32")]
mod guest {
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::PomodoroCapability;
    use eliteforge_agent_capability_wasm_sdk::bindings;
    use eliteforge_agent_capability_wasm_sdk::bindings::exports::tron::capability::tool_provider::Guest;
    use eliteforge_agent_capability_wasm_sdk::bindings::tron::capability::types::{
        OperationKind, ToolDefinition, ToolError, ToolResult,
    };
    use serde_json::{Value, json};

    const DEFAULT_FOCUS_MINUTES: u32 = 25;
    const DEFAULT_BREAK_MINUTES: u32 = 5;
    const MAX_FOCUS_MINUTES: u32 = 180;
    const MAX_BREAK_MINUTES: u32 = 60;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Phase {
        Focus,
        Break,
    }

    impl Phase {
        fn as_str(self) -> &'static str {
            match self {
                Phase::Focus => "focus",
                Phase::Break => "break",
            }
        }
    }

    struct Pomodoro {
        phase: Phase,
        running: bool,
        remaining_seconds: u32,
        duration_seconds: u32,
        completed_sessions: u32,
        /// Unix seconds when the current phase started; 0 while idle.
        started_at: u64,
        /// Unix seconds of the last accounting tick; 0 while paused/idle.
        last_tick_at: u64,
        focus_minutes: u32,
        break_minutes: u32,
    }

    impl Pomodoro {
        const fn new() -> Self {
            Self {
                phase: Phase::Focus,
                running: false,
                remaining_seconds: DEFAULT_FOCUS_MINUTES * 60,
                duration_seconds: DEFAULT_FOCUS_MINUTES * 60,
                completed_sessions: 0,
                started_at: 0,
                last_tick_at: 0,
                focus_minutes: DEFAULT_FOCUS_MINUTES,
                break_minutes: DEFAULT_BREAK_MINUTES,
            }
        }

        /// Idle representation: focus phase, not running, full focus duration.
        fn idle_focus(&mut self) {
            self.phase = Phase::Focus;
            self.running = false;
            self.duration_seconds = self.focus_minutes * 60;
            self.remaining_seconds = self.duration_seconds;
            self.started_at = 0;
            self.last_tick_at = 0;
        }

        /// Account for wall-clock time that passed since the previous call.
        ///
        /// A finished focus phase increments `completed_sessions` and starts the
        /// break automatically; a finished break returns to an idle focus timer.
        /// Overshoot is consumed phase by phase so a status call after a long
        /// gap still lands on the correct phase.
        fn tick(&mut self) {
            if !self.running {
                return;
            }
            let now = now_secs();
            if now < self.last_tick_at {
                // Clock moved backwards; re-anchor without losing the remaining time.
                self.last_tick_at = now;
                return;
            }
            let mut elapsed = (now - self.last_tick_at).min(u32::MAX as u64) as u32;
            self.last_tick_at = now;
            if elapsed == 0 {
                return;
            }
            loop {
                if elapsed < self.remaining_seconds {
                    self.remaining_seconds -= elapsed;
                    break;
                }
                elapsed -= self.remaining_seconds;
                match self.phase {
                    Phase::Focus => {
                        self.completed_sessions = self.completed_sessions.saturating_add(1);
                        self.phase = Phase::Break;
                        self.duration_seconds = self.break_minutes * 60;
                        self.remaining_seconds = self.duration_seconds;
                        // The break began `elapsed` seconds ago when the focus
                        // phase overran into the next phase within this tick.
                        self.started_at = now.saturating_sub(elapsed as u64);
                    }
                    Phase::Break => {
                        self.idle_focus();
                        break;
                    }
                }
            }
        }

        fn snapshot(&self, now: u64) -> Value {
            let progress = if self.duration_seconds == 0 {
                0.0
            } else {
                let done = self.duration_seconds.saturating_sub(self.remaining_seconds) as f64;
                ((done / self.duration_seconds as f64) * 1000.0).round() / 1000.0
            };
            let remaining = self.remaining_seconds;
            let (minutes, seconds) = (remaining / 60, remaining % 60);
            let summary = if self.running {
                match self.phase {
                    Phase::Focus => format!(
                        "Focus timer running: {minutes}m {seconds:02}s left (session {}).",
                        self.completed_sessions + 1
                    ),
                    Phase::Break => format!("Break running: {minutes}m {seconds:02}s left."),
                }
            } else if self.started_at != 0 && self.remaining_seconds > 0 {
                format!(
                    "Focus timer paused: {minutes}m {seconds:02}s left; call pomodoro_start without minutes to resume."
                )
            } else {
                "Pomodoro timer is idle. Call pomodoro_start to begin a focus session.".to_owned()
            };
            json!({
                "phase": self.phase.as_str(),
                "running": self.running,
                "remainingSeconds": self.remaining_seconds,
                "durationSeconds": self.duration_seconds,
                "completedSessions": self.completed_sessions,
                "startedAt": if self.started_at == 0 { Value::Null } else { json!(self.started_at) },
                "focusMinutes": self.focus_minutes,
                "breakMinutes": self.break_minutes,
                "progress": progress,
                "now": now,
                "summary": summary,
            })
        }
    }

    static STATE: Mutex<Pomodoro> = Mutex::new(Pomodoro::new());

    fn failed(message: impl Into<String>) -> ToolError {
        ToolError {
            message: message.into(),
            indeterminate: false,
        }
    }

    fn now_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or(0)
    }

    fn ok(value: Value) -> Result<ToolResult, ToolError> {
        Ok(ToolResult {
            output: serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string()),
            structured: Some(value.to_string()),
        })
    }

    fn parse_arguments(arguments_json: &str) -> Result<Value, ToolError> {
        if arguments_json.trim().is_empty() {
            return Ok(json!({}));
        }
        let value: Value = serde_json::from_str(arguments_json)
            .map_err(|error| failed(format!("invalid arguments: {error}")))?;
        if !value.is_object() {
            return Err(failed("arguments must be a JSON object"));
        }
        Ok(value)
    }

    fn optional_u32(args: &Value, key: &str) -> Result<Option<u32>, ToolError> {
        match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => {
                let number = value
                    .as_u64()
                    .ok_or_else(|| failed(format!("`{key}` must be a non-negative integer")))?;
                u32::try_from(number)
                    .map(Some)
                    .map_err(|_| failed(format!("`{key}` is out of range")))
            }
        }
    }

    fn start(args: &Value) -> Result<Value, ToolError> {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        let explicit_minutes = optional_u32(args, "minutes")?;
        let explicit_break = optional_u32(args, "breakMinutes")?;
        // Account for any elapsed time before deciding what this call means.
        state.tick();
        let now = now_secs();
        let paused = !state.running && state.started_at != 0 && state.remaining_seconds > 0;
        if explicit_minutes.is_none() && paused {
            // No explicit duration while paused means "resume the paused phase".
            if let Some(break_minutes) = explicit_break {
                if !(1..=MAX_BREAK_MINUTES).contains(&break_minutes) {
                    return Err(failed(format!(
                        "`breakMinutes` must be between 1 and {MAX_BREAK_MINUTES}"
                    )));
                }
                state.break_minutes = break_minutes;
            }
            state.running = true;
            state.last_tick_at = now;
            return Ok(state.snapshot(now));
        }
        let minutes = match explicit_minutes {
            Some(minutes) => minutes,
            None => state.focus_minutes.max(1),
        };
        if !(1..=MAX_FOCUS_MINUTES).contains(&minutes) {
            return Err(failed(format!(
                "`minutes` must be between 1 and {MAX_FOCUS_MINUTES}"
            )));
        }
        let break_minutes = match explicit_break {
            Some(minutes) => minutes,
            None => state.break_minutes,
        };
        if !(1..=MAX_BREAK_MINUTES).contains(&break_minutes) {
            return Err(failed(format!(
                "`breakMinutes` must be between 1 and {MAX_BREAK_MINUTES}"
            )));
        }
        state.focus_minutes = minutes;
        state.break_minutes = break_minutes;
        state.phase = Phase::Focus;
        state.running = true;
        state.duration_seconds = minutes * 60;
        state.remaining_seconds = state.duration_seconds;
        state.started_at = now;
        state.last_tick_at = now;
        Ok(state.snapshot(now))
    }

    fn status() -> Value {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        state.tick();
        let now = now_secs();
        state.snapshot(now)
    }

    fn pause() -> Value {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        state.tick();
        if state.running {
            state.running = false;
            state.last_tick_at = 0;
        }
        let now = now_secs();
        state.snapshot(now)
    }

    fn reset(args: &Value) -> Result<Value, ToolError> {
        let mut state = STATE.lock().unwrap_or_else(|error| error.into_inner());
        if args
            .get("clearStats")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            state.completed_sessions = 0;
        }
        let focus = state.focus_minutes.max(1);
        state.focus_minutes = focus;
        state.idle_focus();
        let now = now_secs();
        Ok(state.snapshot(now))
    }

    fn tool_definitions() -> Vec<ToolDefinition> {
        vec![
            ToolDefinition {
                name: "pomodoro_start".into(),
                description: "Start or restart a focus pomodoro session, or resume a paused session. Call without `minutes` while paused to resume the remaining time; pass `minutes` to start a fresh focus session. Defaults to 25 minutes and a 5 minute break; when the focus timer reaches zero it is counted as a completed session and the break starts automatically.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "minutes": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": MAX_FOCUS_MINUTES,
                            "description": "Focus length in minutes (default 25, or the last configured focus length)."
                        },
                        "breakMinutes": {
                            "type": "integer",
                            "minimum": 1,
                            "maximum": MAX_BREAK_MINUTES,
                            "description": "Break length in minutes started after a completed focus session (default 5)."
                        }
                    },
                    "additionalProperties": false
                })
                .to_string(),
                operation_kind: OperationKind::Command,
            },
            ToolDefinition {
                name: "pomodoro_status".into(),
                description: "Return the current pomodoro timer state: phase (focus/break), running, remainingSeconds, durationSeconds, completedSessions, startedAt, progress and a summary. Advances the timer lazily from the wall clock.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                })
                .to_string(),
                operation_kind: OperationKind::Query,
            },
            ToolDefinition {
                name: "pomodoro_pause".into(),
                description: "Pause the running pomodoro timer, keeping the remaining time and completed session count. Call pomodoro_start without minutes to resume the paused phase.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                })
                .to_string(),
                operation_kind: OperationKind::Command,
            },
            ToolDefinition {
                name: "pomodoro_reset".into(),
                description: "Reset the pomodoro timer to an idle focus phase (full focus duration, not running). Completed sessions are kept unless clearStats is true.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {
                        "clearStats": {
                            "type": "boolean",
                            "default": false,
                            "description": "Also reset completedSessions to zero."
                        }
                    },
                    "additionalProperties": false
                })
                .to_string(),
                operation_kind: OperationKind::Command,
            },
        ]
    }

    impl Guest for PomodoroCapability {
        fn list_tools() -> Result<Vec<ToolDefinition>, String> {
            Ok(tool_definitions())
        }

        fn call_tool(name: String, arguments_json: String) -> Result<ToolResult, ToolError> {
            let args = parse_arguments(&arguments_json)?;
            match name.as_str() {
                "pomodoro_start" => ok(start(&args)?),
                "pomodoro_status" => ok(status()),
                "pomodoro_pause" => ok(pause()),
                "pomodoro_reset" => ok(reset(&args)?),
                other => Err(failed(format!("unknown pomodoro tool `{other}`"))),
            }
        }
    }

    bindings::export!(PomodoroCapability with_types_in bindings);
}

/// Type exported to the component model by the guest bindings.
#[derive(Default)]
pub struct PomodoroCapability;
