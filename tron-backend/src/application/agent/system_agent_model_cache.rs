use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::UNIX_EPOCH,
};

use base64::Engine;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use crate::domain::agent::SystemAgentModelRecord;

use super::system_agent_model_probe::{
    deduplicate_models, parse_models_from_json_value_with_version, resolve_executable_path,
};

const CODEX_DISK_CACHE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const CODEX_FUTURE_SKEW_TOLERANCE_MS: i64 = 5 * 60 * 1000;

#[derive(Debug, Clone)]
pub(super) struct ConfigIdentityInfo {
    pub config_identity: String,
    pub binary_signature: Option<String>,
    pub static_cli_version: Option<String>,
    pub has_codex_auth: bool,
}

#[derive(Debug, Clone)]
pub(super) struct CodexDiskCacheHit {
    pub models: Vec<SystemAgentModelRecord>,
    pub fetched_at_ms: i64,
}

#[derive(Debug, Clone)]
pub(super) enum CodexDiskCacheStatus {
    Hit(CodexDiskCacheHit),
    MissingOrInvalid,
}

type InFlightValue = Option<Result<Vec<SystemAgentModelRecord>, String>>;
type InFlightSender = watch::Sender<InFlightValue>;

#[derive(Default)]
pub(super) struct ModelRefreshCoordinator {
    in_flight: Mutex<HashMap<(String, String), InFlightSender>>,
}

pub(super) enum RefreshTicket {
    Leader(RefreshLeaderGuard),
    Follower(watch::Receiver<InFlightValue>),
}

pub(super) struct RefreshLeaderGuard {
    key: (String, String),
    sender: InFlightSender,
    coordinator: Arc<ModelRefreshCoordinator>,
    completed: bool,
}

impl RefreshLeaderGuard {
    pub(super) fn finish(mut self, result: Result<Vec<SystemAgentModelRecord>, String>) {
        self.completed = true;
        {
            let mut guard = self
                .coordinator
                .in_flight
                .lock()
                .expect("model refresh coordinator mutex poisoned");
            guard.remove(&self.key);
        }
        let _ = self.sender.send(Some(result));
    }
}

impl Drop for RefreshLeaderGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        {
            let mut guard = self
                .coordinator
                .in_flight
                .lock()
                .expect("model refresh coordinator mutex poisoned");
            guard.remove(&self.key);
        }
        let _ = self
            .sender
            .send(Some(Err("model refresh cancelled".to_string())));
    }
}

impl ModelRefreshCoordinator {
    pub(super) fn acquire(
        self: &Arc<Self>,
        agent_code: &str,
        config_identity: &str,
    ) -> RefreshTicket {
        let key = (agent_code.to_string(), config_identity.to_string());
        let mut guard = self
            .in_flight
            .lock()
            .expect("model refresh coordinator mutex poisoned");
        if let Some(sender) = guard.get(&key) {
            return RefreshTicket::Follower(sender.subscribe());
        }
        let (sender, _rx) = watch::channel(None);
        guard.insert(key.clone(), sender.clone());
        RefreshTicket::Leader(RefreshLeaderGuard {
            key,
            sender,
            coordinator: Arc::clone(self),
            completed: false,
        })
    }
}

pub(super) fn resolve_config_identity(agent_code: &str, command_name: &str) -> ConfigIdentityInfo {
    let normalized_code = agent_code.trim().to_ascii_lowercase();
    let trimmed_command = command_name.trim();
    let resolved_exe = resolve_executable_path(trimmed_command);
    let canonical_exe = resolved_exe
        .as_deref()
        .map(|path| crate::shared::path::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
    let binary_signature = canonical_exe.as_deref().and_then(compute_binary_signature);
    let static_cli_version = if normalized_code == "codex" {
        canonical_exe
            .as_deref()
            .and_then(detect_static_codex_version)
    } else {
        None
    };

    let mut hasher = Sha256::new();
    update_hash_field(&mut hasher, "agent", &normalized_code);
    update_hash_field(&mut hasher, "command", trimmed_command);
    if let Some(canonical) = &canonical_exe {
        update_hash_field(&mut hasher, "exe", &canonical.to_string_lossy());
    }

    let mut has_codex_auth = false;
    match normalized_code.as_str() {
        "codex" => {
            let codex_home = codex_home_dir();
            if let Some(home) = &codex_home {
                update_hash_field(&mut hasher, "codex_home", &home.to_string_lossy());
                has_codex_auth = hash_codex_identity(&mut hasher, home);
            }
            if let Ok(base_url) = std::env::var("OPENAI_BASE_URL") {
                update_hash_field(&mut hasher, "openai_base_url", base_url.trim());
            }
            if let Ok(api_key) = std::env::var("OPENAI_API_KEY")
                && !api_key.trim().is_empty()
            {
                has_codex_auth = true;
                update_hash_bytes(&mut hasher, "env_openai_api_key", api_key.trim().as_bytes());
            }
        }
        "opencode" => {
            hash_opencode_identity(&mut hasher);
        }
        "dsh" => {
            hash_dsh_identity(&mut hasher);
        }
        "agy" => {
            hash_agy_identity(&mut hasher);
        }
        _ => {}
    }

    ConfigIdentityInfo {
        config_identity: hex::encode(hasher.finalize()),
        binary_signature,
        static_cli_version,
        has_codex_auth,
    }
}

pub(super) fn read_codex_disk_cache(
    identity_info: &ConfigIdentityInfo,
    recorded_cli_version: Option<&str>,
    recorded_external_identity: Option<&str>,
    external_identity_owner: impl Fn(&str) -> Option<String>,
) -> CodexDiskCacheStatus {
    let Some(home) = codex_home_dir() else {
        return CodexDiskCacheStatus::MissingOrInvalid;
    };
    let cache_path = home.join("models_cache.json");
    let Ok(raw) = fs::read_to_string(&cache_path) else {
        return CodexDiskCacheStatus::MissingOrInvalid;
    };
    let Ok(root) = serde_json::from_str::<Value>(&raw) else {
        return CodexDiskCacheStatus::MissingOrInvalid;
    };
    let Some(object) = root.as_object() else {
        return CodexDiskCacheStatus::MissingOrInvalid;
    };

    let Some(fetched_at_str) = object.get("fetched_at").and_then(Value::as_str) else {
        return CodexDiskCacheStatus::MissingOrInvalid;
    };
    let Ok(fetched_at) = chrono::DateTime::parse_from_rfc3339(fetched_at_str.trim()) else {
        return CodexDiskCacheStatus::MissingOrInvalid;
    };
    let fetched_at_ms = fetched_at.timestamp_millis();
    let now_ms = chrono::Utc::now().timestamp_millis();
    if fetched_at_ms > now_ms + CODEX_FUTURE_SKEW_TOLERANCE_MS
        || now_ms.saturating_sub(fetched_at_ms) > CODEX_DISK_CACHE_TTL_MS
    {
        return CodexDiskCacheStatus::MissingOrInvalid;
    }

    let expected_cli_version = recorded_cli_version
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .or(identity_info.static_cli_version.as_deref());
    let cache_client_version = object
        .get("client_version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    if let Some(expected) = expected_cli_version
        && cache_client_version.as_deref() != Some(expected)
    {
        return CodexDiskCacheStatus::MissingOrInvalid;
    }

    let cache_identity = object
        .get("identity")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned);
    if cache_identity.is_some() && !identity_info.has_codex_auth {
        return CodexDiskCacheStatus::MissingOrInvalid;
    }
    if let Some(recorded) = recorded_external_identity
        .map(str::trim)
        .filter(|value| !value.is_empty())
        && cache_identity.as_deref() != Some(recorded)
    {
        return CodexDiskCacheStatus::MissingOrInvalid;
    }
    if let Some(id) = cache_identity.as_deref()
        && let Some(owner) = external_identity_owner(id)
        && owner != identity_info.config_identity
    {
        return CodexDiskCacheStatus::MissingOrInvalid;
    }

    let parsed_cli_version = expected_cli_version
        .or(cache_client_version.as_deref())
        .and_then(|value| semver::Version::parse(value.trim_start_matches('v')).ok());
    let Some(models_value) = object.get("models") else {
        return CodexDiskCacheStatus::MissingOrInvalid;
    };
    let models = deduplicate_models(parse_models_from_json_value_with_version(
        models_value,
        parsed_cli_version.as_ref(),
    ));
    if models.is_empty() {
        return CodexDiskCacheStatus::MissingOrInvalid;
    }

    CodexDiskCacheStatus::Hit(CodexDiskCacheHit {
        models,
        fetched_at_ms,
    })
}

pub(super) fn read_codex_disk_cache_identity() -> Option<String> {
    let home = codex_home_dir()?;
    let raw = fs::read_to_string(home.join("models_cache.json")).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    value
        .get("identity")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn user_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

fn codex_home_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CODEX_HOME") {
        let path = PathBuf::from(dir);
        if !path.as_os_str().is_empty() {
            return Some(path);
        }
    }
    user_home_dir().map(|home| home.join(".codex"))
}

fn dsh_home_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("DSH_HOME") {
        let path = PathBuf::from(dir);
        if !path.as_os_str().is_empty() {
            return Some(path);
        }
    }
    user_home_dir().map(|home| home.join(".dsh"))
}

fn compute_binary_signature(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    let modified_ms = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    Some(format!(
        "{}|{}|{}",
        path.to_string_lossy(),
        metadata.len(),
        modified_ms
    ))
}

fn detect_static_codex_version(canonical_exe: &Path) -> Option<String> {
    let components: Vec<String> = canonical_exe
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect();
    for pair in components.windows(2) {
        if pair[0].eq_ignore_ascii_case("codex")
            && semver::Version::parse(pair[1].trim_start_matches('v')).is_ok()
        {
            return Some(pair[1].trim_start_matches('v').to_string());
        }
    }
    if let Some(exe_dir) = canonical_exe.parent() {
        for candidate in [
            exe_dir.join("package.json"),
            exe_dir.join("../package.json"),
            exe_dir.join("../lib/node_modules/@openai/codex/package.json"),
        ] {
            if let Ok(raw) = fs::read_to_string(&candidate)
                && let Ok(pkg) = serde_json::from_str::<Value>(&raw)
                && pkg.get("name").and_then(Value::as_str) == Some("@openai/codex")
                && let Some(version) = pkg.get("version").and_then(Value::as_str)
            {
                let trimmed = version.trim().trim_start_matches('v');
                if semver::Version::parse(trimmed).is_ok() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

fn hash_codex_identity(hasher: &mut Sha256, codex_home: &Path) -> bool {
    let mut has_auth = false;
    let auth_path = codex_home.join("auth.json");
    if let Ok(raw) = fs::read_to_string(&auth_path) {
        if let Ok(auth) = serde_json::from_str::<Value>(&raw) {
            if let Some(mode) = auth.get("auth_mode").and_then(Value::as_str) {
                update_hash_field(hasher, "auth_mode", mode.trim());
            }
            if let Some(api_key) = auth.get("OPENAI_API_KEY").and_then(Value::as_str)
                && !api_key.trim().is_empty()
            {
                has_auth = true;
                update_hash_bytes(hasher, "auth_api_key", api_key.trim().as_bytes());
            }
            if let Some(tokens) = auth.get("tokens").and_then(Value::as_object) {
                if tokens
                    .get("access_token")
                    .and_then(Value::as_str)
                    .is_some_and(|value| !value.trim().is_empty())
                    || tokens
                        .get("account_id")
                        .and_then(Value::as_str)
                        .is_some_and(|value| !value.trim().is_empty())
                {
                    has_auth = true;
                }
                if let Some(account_id) = tokens.get("account_id").and_then(Value::as_str) {
                    update_hash_field(hasher, "account_id", account_id.trim());
                }
                if let Some(id_token) = tokens.get("id_token").and_then(Value::as_str)
                    && let Some(claims) = decode_jwt_payload(id_token)
                {
                    for claim_key in ["sub", "email"] {
                        if let Some(val) = claims.get(claim_key).and_then(Value::as_str) {
                            update_hash_field(hasher, claim_key, val.trim());
                        }
                    }
                    if let Some(auth_claim) = claims
                        .get("https://api.openai.com/auth")
                        .and_then(Value::as_object)
                    {
                        for key in [
                            "chatgpt_user_id",
                            "chatgpt_account_id",
                            "chatgpt_plan_type",
                            "user_id",
                        ] {
                            if let Some(val) = auth_claim.get(key).and_then(Value::as_str) {
                                update_hash_field(hasher, key, val.trim());
                            }
                        }
                    }
                }
            }
        } else {
            has_auth = !raw.trim().is_empty();
            update_hash_bytes(hasher, "auth_raw", raw.as_bytes());
        }
    }

    let config_path = codex_home.join("config.toml");
    if let Ok(raw) = fs::read_to_string(&config_path) {
        let mut current_section = String::new();
        for line in raw.lines() {
            let trimmed = line.split('#').next().unwrap_or("").trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                current_section = trimmed.to_ascii_lowercase();
                if current_section.starts_with("[model_providers")
                    || current_section.starts_with("[profiles")
                {
                    update_hash_field(hasher, "toml_sec", &current_section);
                }
                continue;
            }
            let is_relevant_top = current_section.is_empty()
                && (trimmed.starts_with("profile")
                    || trimmed.starts_with("model_provider")
                    || trimmed.starts_with("chatgpt_base_url")
                    || trimmed.starts_with("openai_base_url")
                    || trimmed.starts_with("oss_provider"));
            let is_relevant_section = current_section.starts_with("[model_providers")
                || current_section.starts_with("[profiles");
            if is_relevant_top || is_relevant_section {
                update_hash_field(hasher, "toml_kv", trimmed);
            }
        }
    }
    has_auth
}

fn decode_jwt_payload(token: &str) -> Option<Value> {
    let payload_b64 = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload_b64))
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn hash_opencode_identity(hasher: &mut Sha256) {
    if let Ok(config_file) = std::env::var("OPENCODE_CONFIG")
        && !config_file.trim().is_empty()
    {
        let path = PathBuf::from(config_file.trim());
        update_hash_field(hasher, "opencode_config_env", &path.to_string_lossy());
        hash_file_if_present(hasher, "opencode_config_env_data", &path);
    }
    let config_dir = std::env::var_os("OPENCODE_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|value| !value.is_empty())
                .map(|dir| PathBuf::from(dir).join("opencode"))
        })
        .or_else(|| user_home_dir().map(|home| home.join(".config").join("opencode")));
    if let Some(dir) = config_dir {
        update_hash_field(hasher, "opencode_config_dir", &dir.to_string_lossy());
        hash_file_if_present(hasher, "opencode_json", &dir.join("opencode.json"));
        hash_file_if_present(hasher, "opencode_jsonc", &dir.join("opencode.jsonc"));
    }

    let data_dir = std::env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(|dir| PathBuf::from(dir).join("opencode"))
        .or_else(|| user_home_dir().map(|home| home.join(".local").join("share").join("opencode")));
    if let Some(dir) = data_dir {
        update_hash_field(hasher, "opencode_data_dir", &dir.to_string_lossy());
        hash_file_if_present(hasher, "opencode_auth", &dir.join("auth.json"));
        hash_file_if_present(hasher, "opencode_account", &dir.join("account.json"));
    }
}

fn hash_dsh_identity(hasher: &mut Sha256) {
    update_hash_field(hasher, "dsh_profile", "desktop");
    if let Some(home) = dsh_home_dir() {
        update_hash_field(hasher, "dsh_home", &home.to_string_lossy());
        hash_file_if_present(
            hasher,
            "dsh_desktop_patch",
            &home.join("profiles/desktop/cordis.patch.yml"),
        );
        hash_file_if_present(
            hasher,
            "dsh_headless_patch",
            &home.join("profiles/headless/cordis.patch.yml"),
        );
        hash_file_if_present(hasher, "dsh_root_patch", &home.join("cordis.patch.yml"));
        hash_file_if_present(hasher, "dsh_credentials", &home.join(".credentials.yaml"));
    }
}

fn hash_agy_identity(hasher: &mut Sha256) {
    if let Some(home) = user_home_dir() {
        let agy_dir = home.join(".gemini").join("antigravity-cli");
        update_hash_field(hasher, "agy_dir", &agy_dir.to_string_lossy());
        hash_file_if_present(hasher, "agy_settings", &agy_dir.join("settings.json"));
        hash_file_if_present(
            hasher,
            "agy_jetski_state",
            &agy_dir.join("jetski_state.pbtxt"),
        );
    }
}

fn hash_file_if_present(hasher: &mut Sha256, label: &str, path: &Path) {
    if let Ok(bytes) = fs::read(path) {
        update_hash_bytes(hasher, label, &bytes);
    }
}

fn update_hash_field(hasher: &mut Sha256, label: &str, value: &str) {
    update_hash_bytes(hasher, label, value.as_bytes());
}

fn update_hash_bytes(hasher: &mut Sha256, label: &str, bytes: &[u8]) {
    hasher.update(label.as_bytes());
    hasher.update(b":");
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
    hasher.update(b";");
}
