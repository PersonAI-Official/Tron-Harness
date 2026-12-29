use serde::{Deserialize, Serialize};

/// Budgets for one model call and the enclosing operation (including retries).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelInvocationTimeouts {
    pub call_timeout_seconds: u64,
    pub operation_timeout_seconds: u64,
}

impl ModelInvocationTimeouts {
    /// Startup/diagnostic validation. These messages surface in backend logs and
    /// as the detail of the localized `SYSTEM_CONFIG_INVALID` response; there is
    /// no request locale while configuration loads, so they stay stable
    /// technical diagnostics instead of user-facing prose.
    fn validate(&self, scope: &str) -> Result<(), String> {
        if self.call_timeout_seconds == 0
            || self.operation_timeout_seconds < self.call_timeout_seconds
        {
            return Err(format!(
                "invalid model invocation timeouts for {scope}: callTimeoutSeconds must be greater than zero and operationTimeoutSeconds must not be shorter than the per-call timeout"
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct EmbeddingInvocationConfig {
    pub call_timeout_seconds: u64,
    pub operation_timeout_seconds: u64,
    pub max_batch_inputs: usize,
    pub max_batch_tokens: usize,
}

impl Default for EmbeddingInvocationConfig {
    fn default() -> Self {
        Self {
            call_timeout_seconds: 180,
            operation_timeout_seconds: 600,
            max_batch_inputs: 32,
            max_batch_tokens: 32_768,
        }
    }
}

impl EmbeddingInvocationConfig {
    pub fn timeouts(&self) -> ModelInvocationTimeouts {
        ModelInvocationTimeouts {
            call_timeout_seconds: self.call_timeout_seconds,
            operation_timeout_seconds: self.operation_timeout_seconds,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct OpenCodeInvocationConfig {
    pub agent: Option<String>,
    pub auto_approve: bool,
    pub startup_timeout_seconds: u64,
    pub idle_timeout_seconds: u64,
}

impl Default for OpenCodeInvocationConfig {
    fn default() -> Self {
        Self {
            agent: Some("build".into()),
            auto_approve: true,
            startup_timeout_seconds: 20,
            idle_timeout_seconds: 600,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ModelInvocationConfig {
    pub default_output_tokens: u32,
    pub max_request_bytes: usize,
    pub text: ModelInvocationTimeouts,
    pub embedding: EmbeddingInvocationConfig,
    pub rerank: ModelInvocationTimeouts,
    pub verification: ModelInvocationTimeouts,
    pub agent_run_timeout_seconds: u64,
    pub external_agent: ModelInvocationTimeouts,
    pub opencode: OpenCodeInvocationConfig,
}

impl Default for ModelInvocationConfig {
    fn default() -> Self {
        Self {
            default_output_tokens: 65_536,
            max_request_bytes: 16 * 1024 * 1024,
            text: ModelInvocationTimeouts {
                call_timeout_seconds: 300,
                operation_timeout_seconds: 900,
            },
            embedding: EmbeddingInvocationConfig::default(),
            rerank: ModelInvocationTimeouts {
                call_timeout_seconds: 60,
                operation_timeout_seconds: 180,
            },
            verification: ModelInvocationTimeouts {
                call_timeout_seconds: 60,
                operation_timeout_seconds: 180,
            },
            agent_run_timeout_seconds: 3 * 24 * 60 * 60,
            external_agent: ModelInvocationTimeouts {
                call_timeout_seconds: 3600,
                operation_timeout_seconds: 3600,
            },
            opencode: OpenCodeInvocationConfig::default(),
        }
    }
}

impl ModelInvocationConfig {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.default_output_tokens == 0 {
            return Err("defaultOutputTokens must be greater than zero".into());
        }
        if !(64 * 1024..=256 * 1024 * 1024).contains(&self.max_request_bytes) {
            return Err(
                "maxRequestBytes must be between 65536 (64 KiB) and 268435456 (256 MiB)".into(),
            );
        }
        for (scope, limits) in [
            ("text", &self.text),
            ("rerank", &self.rerank),
            ("verification", &self.verification),
            ("externalAgent", &self.external_agent),
            ("embedding", &self.embedding.timeouts()),
        ] {
            limits.validate(scope)?;
        }
        if self.embedding.max_batch_inputs == 0 || self.embedding.max_batch_tokens == 0 {
            return Err(
                "embedding maxBatchInputs and maxBatchTokens must be greater than zero".into(),
            );
        }
        if self.agent_run_timeout_seconds == 0 {
            return Err("agentRunTimeoutSeconds must be greater than zero".into());
        }
        if self.opencode.startup_timeout_seconds == 0 || self.opencode.idle_timeout_seconds == 0 {
            return Err(
                "opencode startupTimeoutSeconds and idleTimeoutSeconds must be greater than zero"
                    .into(),
            );
        }
        if tokio::time::Instant::now()
            .checked_add(std::time::Duration::from_secs(
                self.agent_run_timeout_seconds,
            ))
            .is_none()
        {
            return Err("agentRunTimeoutSeconds is out of the supported range".into());
        }
        Ok(())
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ModelInvocationFileConfig {
    default_output_tokens: Option<u32>,
    max_request_bytes: Option<usize>,
    text: Option<TimeoutFileConfig>,
    embedding: Option<EmbeddingFileConfig>,
    rerank: Option<TimeoutFileConfig>,
    verification: Option<TimeoutFileConfig>,
    agent_model_timeout_seconds: Option<u64>,
    agent_run_timeout_seconds: Option<u64>,
    // Existing local application.yaml files may still contain the old derived
    // budget. Ignore it so the new three-day default takes effect.
    agent_step_timeout_seconds: Option<u64>,
    external_agent: Option<TimeoutFileConfig>,
    opencode: Option<OpenCodeInvocationFileConfig>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OpenCodeInvocationFileConfig {
    agent: Option<String>,
    auto_approve: Option<bool>,
    startup_timeout_seconds: Option<u64>,
    idle_timeout_seconds: Option<u64>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TimeoutFileConfig {
    call_timeout_seconds: Option<u64>,
    operation_timeout_seconds: Option<u64>,
}
impl TimeoutFileConfig {
    fn apply(self, current: &mut ModelInvocationTimeouts) {
        if let Some(value) = self.call_timeout_seconds {
            current.call_timeout_seconds = value;
        }
        if let Some(value) = self.operation_timeout_seconds {
            current.operation_timeout_seconds = value;
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EmbeddingFileConfig {
    call_timeout_seconds: Option<u64>,
    operation_timeout_seconds: Option<u64>,
    max_batch_inputs: Option<usize>,
    max_batch_tokens: Option<usize>,
}

impl ModelInvocationConfig {
    pub(super) fn apply_overrides(&mut self, file: ModelInvocationFileConfig) {
        let _ = file.agent_step_timeout_seconds;
        if let Some(value) = file.default_output_tokens {
            self.default_output_tokens = value;
        }
        if let Some(value) = file.max_request_bytes {
            self.max_request_bytes = value;
        }
        for (overrides, current) in [
            (file.text, &mut self.text),
            (file.rerank, &mut self.rerank),
            (file.verification, &mut self.verification),
            (file.external_agent, &mut self.external_agent),
        ] {
            if let Some(overrides) = overrides {
                overrides.apply(current);
            }
        }
        // Retired: slow streams must not be terminated by a per-model deadline.
        let _ = file.agent_model_timeout_seconds;
        if let Some(value) = file.agent_run_timeout_seconds {
            self.agent_run_timeout_seconds = value;
        }
        if let Some(value) = file.opencode {
            if let Some(v) = value.agent {
                self.opencode.agent = Some(v).filter(|s| !s.trim().is_empty());
            }
            if let Some(v) = value.auto_approve {
                self.opencode.auto_approve = v;
            }
            if let Some(v) = value.startup_timeout_seconds {
                self.opencode.startup_timeout_seconds = v;
            }
            if let Some(v) = value.idle_timeout_seconds {
                self.opencode.idle_timeout_seconds = v;
            }
        }
        if let Some(value) = file.embedding {
            if let Some(v) = value.call_timeout_seconds {
                self.embedding.call_timeout_seconds = v;
            }
            if let Some(v) = value.operation_timeout_seconds {
                self.embedding.operation_timeout_seconds = v;
            }
            if let Some(v) = value.max_batch_inputs {
                self.embedding.max_batch_inputs = v;
            }
            if let Some(v) = value.max_batch_tokens {
                self.embedding.max_batch_tokens = v;
            }
        }
    }
}
