use std::sync::{Arc, Mutex};

use crate::config::AppConfig;

/// Published after a successful settings save; services share this handle.
#[derive(Clone)]
pub struct BackendRuntimeConfig(pub(super) Arc<Mutex<AppConfig>>);

impl BackendRuntimeConfig {
    pub fn new(config: AppConfig) -> Self {
        Self(Arc::new(Mutex::new(config)))
    }

    pub fn snapshot(&self) -> AppConfig {
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }
}

pub(super) fn supports_hot_update(path: &str) -> bool {
    path.starts_with("modelInvocation.")
        || path.starts_with("shortTermMemory.")
        || path.starts_with("capabilityCenter.")
        || matches!(
            path,
            "navigation.maxDepth"
                | "terminalWorkingDirectory"
                | "resource.limits.attributesMaxBytes"
                | "resource.limits.maxBinaryBytes"
                | "resource.limits.maxCommitBytes"
                | "resource.limits.maxBinaryNameLength"
        )
}

pub(super) fn apply_hot_settings(current: &mut AppConfig, next: AppConfig, paths: &[String]) {
    let changed = |prefix: &str| paths.iter().any(|path| path.starts_with(prefix));
    if changed("modelInvocation.") {
        current.model_invocation = next.model_invocation;
    }
    if changed("shortTermMemory.") {
        current.short_term_memory = next.short_term_memory;
    }
    if changed("resource.limits.") {
        current.resource.limits.attributes_max_bytes = next.resource.limits.attributes_max_bytes;
        current.resource.limits.max_binary_bytes = next.resource.limits.max_binary_bytes;
        current.resource.limits.max_commit_bytes = next.resource.limits.max_commit_bytes;
        current.resource.limits.max_binary_name_length =
            next.resource.limits.max_binary_name_length;
    }
    if changed("navigation.") {
        current.navigation = next.navigation;
    }
    if changed("terminalWorkingDirectory") {
        current.terminal_working_directory = next.terminal_working_directory;
    }
    if changed("capabilityCenter.") {
        current.capability_center = next.capability_center;
    }
}
