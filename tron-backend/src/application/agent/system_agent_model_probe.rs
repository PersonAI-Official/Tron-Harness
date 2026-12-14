use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::Value;

use crate::domain::agent::SystemAgentModelRecord;

#[derive(Debug, Clone)]
pub(super) struct ProbedSystemAgentModels {
    pub models: Vec<SystemAgentModelRecord>,
    pub cli_version: Option<String>,
}

pub(super) trait SystemCommandProbe: Send + Sync {
    fn is_available(&self, command_name: &str) -> Result<bool, String>;
    fn list_models(
        &self,
        agent_code: &str,
        command_name: &str,
    ) -> Result<ProbedSystemAgentModels, String>;
}

#[derive(Debug, Clone, Default)]
pub(super) struct ProcessSystemCommandProbe;

impl SystemCommandProbe for ProcessSystemCommandProbe {
    fn is_available(&self, command_name: &str) -> Result<bool, String> {
        Ok(resolve_executable_path(command_name).is_some())
    }

    fn list_models(
        &self,
        agent_code: &str,
        command_name: &str,
    ) -> Result<ProbedSystemAgentModels, String> {
        let agent_code = agent_code.trim().to_ascii_lowercase();
        let command_name = command_name.trim();
        if command_name.is_empty() {
            return Ok(ProbedSystemAgentModels {
                models: Vec::new(),
                cli_version: None,
            });
        }
        let effective_command = resolve_effective_command(command_name);
        if agent_code == "dsh" {
            let catalog = eliteforge_agent_capability_official_local_first::external::DshModelProbe::discover_blocking(
                effective_command.as_ref(),
                eliteforge_agent_capability_official_local_first::external::DshCliOptions {
                    reuse_stored_credentials: true,
                    provider_profile: Some("desktop".into()),
                    ..Default::default()
                },
            )
            .map_err(|e| e.to_string())?;
            if catalog.models.is_empty() && !catalog.errors.is_empty() {
                return Err(catalog.errors.join("; "));
            }
            let models = catalog
                .models
                .into_iter()
                .map(|m| SystemAgentModelRecord {
                    model_id: format!("{}/{}", m.provider, m.model),
                    display_name: m.display_name,
                    context_window_tokens: m.context_window_tokens,
                    supported_reasoning_efforts: crate::domain::reasoning::ReasoningEffort::ALL
                        .into_iter()
                        .filter(|effort| {
                            m.reasoning_efforts.iter().any(|id| {
                                id.eq_ignore_ascii_case(if effort.provider_value() == "none" {
                                    "off"
                                } else {
                                    effort.provider_value()
                                })
                            })
                        })
                        .collect(),
                })
                .collect();
            return Ok(ProbedSystemAgentModels {
                models: deduplicate_models(models),
                cli_version: None,
            });
        }

        let command_plans = command_plans_for_agent(&agent_code);
        if command_plans.is_empty() {
            return Ok(ProbedSystemAgentModels {
                models: Vec::new(),
                cli_version: None,
            });
        }

        let mut failures = Vec::new();
        for plan in command_plans {
            let plan_display = plan.join(" ");
            let output = Command::new(effective_command.as_ref())
                .args(&plan)
                .env("NO_COLOR", "1")
                .output()
                .map_err(|error| error.to_string())?;
            if !output.status.success() {
                failures.push(format!("`{plan_display}`"));
                continue;
            }
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let models = parse_system_agent_models_output(&stdout);
            if !models.is_empty() {
                let cli_version = if agent_code == "codex" {
                    probe_cli_version(effective_command.as_ref())
                } else {
                    None
                };
                return Ok(ProbedSystemAgentModels {
                    models,
                    cli_version,
                });
            }
        }

        if failures.is_empty() {
            let cli_version = if agent_code == "codex" {
                probe_cli_version(effective_command.as_ref())
            } else {
                None
            };
            Ok(ProbedSystemAgentModels {
                models: Vec::new(),
                cli_version,
            })
        } else {
            Err(format!(
                "model listing commands returned no usable output: {}",
                failures.join(", ")
            ))
        }
    }
}

#[cfg(any(windows, test))]
const WINDOWS_SPAWNABLE_EXTENSIONS: [&str; 4] = [".com", ".exe", ".bat", ".cmd"];

/// Resolve `command_name` to a directly spawnable executable path when found,
/// otherwise return the trimmed input verbatim so downstream errors report it.
pub(super) fn resolve_effective_command(command_name: &str) -> Cow<'_, str> {
    let trimmed = command_name.trim();
    match resolve_executable_path(trimmed).and_then(|path| path.into_os_string().into_string().ok())
    {
        Some(resolved) => Cow::Owned(resolved),
        None => Cow::Borrowed(trimmed),
    }
}

pub(super) fn resolve_executable_path(command_name: &str) -> Option<PathBuf> {
    let command_name = command_name.trim();
    if command_name.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        let pathext = std::env::var("PATHEXT").ok();
        let path_var = std::env::var_os("PATH");
        let search_dirs: Vec<PathBuf> = path_var
            .as_deref()
            .map(|value| std::env::split_paths(value).collect())
            .unwrap_or_default();
        resolve_windows_executable_in_paths(command_name, &search_dirs, pathext.as_deref())
    }
    #[cfg(not(windows))]
    {
        if command_name.contains(std::path::MAIN_SEPARATOR) || command_name.contains('/') {
            let path = Path::new(command_name);
            return is_executable_file(path).then(|| path.to_path_buf());
        }
        let path_var = std::env::var_os("PATH")?;
        for dir in std::env::split_paths(&path_var) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            let candidate = dir.join(command_name);
            if is_executable_file(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

#[cfg(any(windows, test))]
fn has_windows_spawnable_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            WINDOWS_SPAWNABLE_EXTENSIONS
                .iter()
                .any(|allowed| allowed[1..].eq_ignore_ascii_case(ext))
        })
}

#[cfg(any(windows, test))]
fn filter_windows_pathext(pathext: Option<&str>) -> Vec<String> {
    let parsed: Vec<String> = pathext
        .unwrap_or("")
        .split(';')
        .map(str::trim)
        .filter(|ext| !ext.is_empty())
        .map(|ext| {
            if ext.starts_with('.') {
                ext.to_string()
            } else {
                format!(".{ext}")
            }
        })
        .filter(|ext| {
            WINDOWS_SPAWNABLE_EXTENSIONS
                .iter()
                .any(|allowed| allowed.eq_ignore_ascii_case(ext))
        })
        .collect();
    if parsed.is_empty() {
        WINDOWS_SPAWNABLE_EXTENSIONS
            .iter()
            .map(|ext| (*ext).to_string())
            .collect()
    } else {
        parsed
    }
}

#[cfg(any(windows, test))]
fn resolve_windows_path_candidate(base: &Path, pathext: Option<&str>) -> Option<PathBuf> {
    if has_windows_spawnable_extension(base) {
        return base.is_file().then(|| base.to_path_buf());
    }
    for ext in filter_windows_pathext(pathext) {
        let mut candidate = base.as_os_str().to_os_string();
        candidate.push(&ext);
        let candidate = PathBuf::from(candidate);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(any(windows, test))]
fn resolve_windows_executable_in_paths(
    command_name: &str,
    search_dirs: &[PathBuf],
    pathext: Option<&str>,
) -> Option<PathBuf> {
    if command_name.contains('\\')
        || command_name.contains('/')
        || command_name.contains(std::path::MAIN_SEPARATOR)
    {
        return resolve_windows_path_candidate(Path::new(command_name), pathext);
    }
    for dir in search_dirs {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Some(candidate) = resolve_windows_path_candidate(&dir.join(command_name), pathext) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(not(windows))]
fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn probe_cli_version(command_name: &str) -> Option<String> {
    let output = Command::new(command_name)
        .arg("--version")
        .env("NO_COLOR", "1")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    extract_semver_token(&stdout)
}

pub(super) fn extract_semver_token(text: &str) -> Option<String> {
    for token in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')) {
        let candidate = token.trim().trim_start_matches('v');
        if candidate.is_empty() {
            continue;
        }
        if semver::Version::parse(candidate).is_ok() {
            return Some(candidate.to_string());
        }
    }
    None
}

fn command_plans_for_agent(agent_code: &str) -> Vec<Vec<&'static str>> {
    match agent_code {
        "codex" => vec![
            vec!["debug", "models"],
            vec!["models", "--json"],
            vec!["model", "list", "--json"],
            vec!["models"],
        ],
        "opencode" => vec![
            vec!["models"],
            vec!["models", "--format", "json"],
            vec!["models", "--json"],
        ],
        _ => Vec::new(),
    }
}

pub(super) fn parse_system_agent_models_output(output: &str) -> Vec<SystemAgentModelRecord> {
    let trimmed = output.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        let parsed = parse_models_from_json_value(&value);
        if !parsed.is_empty() {
            return deduplicate_models(parsed);
        }
    }

    let mut records = Vec::new();
    for line in trimmed.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                records.extend(parse_models_from_json_value(&value));
            }
            continue;
        }
        if line.starts_with('[')
            || line.eq_ignore_ascii_case("model")
            || line.eq_ignore_ascii_case("models")
            || line.eq_ignore_ascii_case("id")
        {
            continue;
        }
        records.push(SystemAgentModelRecord {
            supported_reasoning_efforts: Vec::new(),
            model_id: line.to_string(),
            display_name: line.to_string(),
            context_window_tokens: None,
        });
    }
    deduplicate_models(records)
}

pub(super) fn parse_models_from_json_value(value: &Value) -> Vec<SystemAgentModelRecord> {
    parse_models_from_json_value_with_version(value, None)
}

pub(super) fn parse_models_from_json_value_with_version(
    value: &Value,
    cli_version: Option<&semver::Version>,
) -> Vec<SystemAgentModelRecord> {
    match value {
        Value::Array(items) => items
            .iter()
            .flat_map(|item| parse_models_from_json_value_with_version(item, cli_version))
            .collect(),
        Value::Object(object) => {
            if let Some(list) = object
                .get("models")
                .or_else(|| object.get("data"))
                .or_else(|| object.get("items"))
                .or_else(|| object.get("records"))
            {
                return parse_models_from_json_value_with_version(list, cli_version);
            }

            if !is_model_visible(object, cli_version) {
                return Vec::new();
            }

            let model_id = object
                .get("id")
                .or_else(|| object.get("model"))
                .or_else(|| object.get("modelId"))
                .or_else(|| object.get("model_id"))
                .or_else(|| object.get("slug"))
                .or_else(|| object.get("name"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());

            let display_name = object
                .get("displayName")
                .or_else(|| object.get("display_name"))
                .or_else(|| object.get("display"))
                .or_else(|| object.get("title"))
                .or_else(|| object.get("name"))
                .or_else(|| object.get("model"))
                .or_else(|| object.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty());
            let context_window_tokens = parse_context_window_tokens_from_object(object);

            match model_id {
                Some(model_id) => vec![SystemAgentModelRecord {
                    supported_reasoning_efforts: parse_reasoning_efforts(object),
                    model_id: model_id.to_string(),
                    display_name: display_name.unwrap_or(model_id).to_string(),
                    context_window_tokens,
                }],
                None => Vec::new(),
            }
        }
        Value::String(value) => {
            let model_id = value.trim();
            if model_id.is_empty() {
                Vec::new()
            } else {
                vec![SystemAgentModelRecord {
                    supported_reasoning_efforts: Vec::new(),
                    model_id: model_id.to_string(),
                    display_name: model_id.to_string(),
                    context_window_tokens: None,
                }]
            }
        }
        _ => Vec::new(),
    }
}

fn is_model_visible(
    object: &serde_json::Map<String, Value>,
    cli_version: Option<&semver::Version>,
) -> bool {
    if let Some(visibility) = object.get("visibility").and_then(Value::as_str)
        && !visibility.trim().eq_ignore_ascii_case("list")
    {
        return false;
    }
    if let Some(current_version) = cli_version
        && let Some(min_version_str) = object
            .get("minimal_client_version")
            .or_else(|| object.get("minimalClientVersion"))
            .and_then(Value::as_str)
        && let Ok(min_version) =
            semver::Version::parse(min_version_str.trim().trim_start_matches('v'))
        && current_version < &min_version
    {
        return false;
    }
    true
}

fn parse_context_window_tokens_from_object(object: &serde_json::Map<String, Value>) -> Option<u32> {
    let top_level = [
        "contextWindowTokens",
        "context_window_tokens",
        "contextWindow",
        "context_window",
        "maxContextTokens",
        "max_context_tokens",
        "maxInputTokens",
        "max_input_tokens",
    ];
    for key in top_level {
        if let Some(value) = object.get(key)
            && let Some(tokens) = parse_u32_value(value)
        {
            return Some(tokens);
        }
    }
    if let Some(context) = object
        .get("context")
        .or_else(|| object.get("limits"))
        .or_else(|| object.get("window"))
        .and_then(Value::as_object)
    {
        for key in [
            "tokens",
            "maxTokens",
            "max_tokens",
            "maxInputTokens",
            "max_input_tokens",
        ] {
            if let Some(value) = context.get(key)
                && let Some(tokens) = parse_u32_value(value)
            {
                return Some(tokens);
            }
        }
    }
    None
}

fn parse_u32_value(value: &Value) -> Option<u32> {
    match value {
        Value::Number(number) => number.as_u64().and_then(|v| u32::try_from(v).ok()),
        Value::String(value) => value.trim().parse::<u32>().ok(),
        _ => None,
    }
}

pub(super) fn deduplicate_models(
    models: Vec<SystemAgentModelRecord>,
) -> Vec<SystemAgentModelRecord> {
    let mut seen = std::collections::BTreeSet::<String>::new();
    let mut deduplicated = Vec::new();
    for model in models {
        let key = model.model_id.trim().to_ascii_lowercase();
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        deduplicated.push(model);
    }
    deduplicated
}

fn parse_reasoning_efforts(
    object: &serde_json::Map<String, Value>,
) -> Vec<crate::domain::reasoning::ReasoningEffort> {
    let values = object
        .get("supportedReasoningEfforts")
        .or_else(|| object.get("supportedReasoningEffort"))
        .or_else(|| object.get("supported_reasoning_levels"))
        .or_else(|| object.get("variants"));
    let names: Vec<&str> = match values {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item.get("effort").and_then(Value::as_str))
            })
            .collect(),
        Some(Value::Object(items)) => items.keys().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    crate::domain::reasoning::ReasoningEffort::ALL
        .into_iter()
        .filter(|effort| {
            names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(effort.provider_value()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_windows_pathext_keeps_only_spawnable_extensions_in_order() {
        assert_eq!(
            filter_windows_pathext(Some(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.PS1")),
            vec![".COM", ".EXE", ".BAT", ".CMD"]
        );
        assert_eq!(
            filter_windows_pathext(Some("cmd;exe;.py")),
            vec![".cmd", ".exe"]
        );
        assert_eq!(
            filter_windows_pathext(Some(".JS;.VBS;.PS1")),
            vec![".com", ".exe", ".bat", ".cmd"]
        );
        assert_eq!(
            filter_windows_pathext(None),
            vec![".com", ".exe", ".bat", ".cmd"]
        );
    }

    #[test]
    fn windows_resolution_skips_extensionless_and_script_shims_in_favor_of_cmd_or_exe() {
        let dir = tempfile::tempdir().unwrap();
        let sh_shim = dir.path().join("dsh");
        let ps1_shim = dir.path().join("dsh.ps1");
        let js_shim = dir.path().join("dsh.js");
        let cmd_shim = dir.path().join("dsh.cmd");
        std::fs::write(&sh_shim, "#!/bin/sh\necho hi\n").unwrap();
        std::fs::write(&ps1_shim, "Write-Host hi\n").unwrap();
        std::fs::write(&js_shim, "console.log('hi');\n").unwrap();
        std::fs::write(&cmd_shim, "@echo off\r\n").unwrap();

        let search_dirs = vec![dir.path().to_path_buf()];
        let resolved = resolve_windows_executable_in_paths(
            "dsh",
            &search_dirs,
            Some(".com;.exe;.bat;.cmd;.vbs;.js;.ps1"),
        );
        assert_eq!(resolved.as_deref(), Some(cmd_shim.as_path()));

        let exe_shim = dir.path().join("dsh.exe");
        std::fs::write(&exe_shim, "MZ").unwrap();
        let resolved_exe =
            resolve_windows_executable_in_paths("dsh", &search_dirs, Some(".com;.exe;.bat;.cmd"));
        assert_eq!(resolved_exe.as_deref(), Some(exe_shim.as_path()));
    }

    #[test]
    fn windows_resolution_ignores_extensionless_only_and_resolves_explicit_path_extensions() {
        let dir = tempfile::tempdir().unwrap();
        let sh_shim = dir.path().join("dsh");
        std::fs::write(&sh_shim, "#!/bin/sh\n").unwrap();

        let search_dirs = vec![dir.path().to_path_buf()];
        assert_eq!(
            resolve_windows_executable_in_paths("dsh", &search_dirs, Some(".com;.exe;.bat;.cmd")),
            None
        );

        let path_without_ext = dir.path().join("dsh").to_string_lossy().into_owned();
        assert_eq!(
            resolve_windows_executable_in_paths(
                &path_without_ext,
                &[],
                Some(".com;.exe;.bat;.cmd")
            ),
            None
        );

        let cmd_shim = dir.path().join("dsh.cmd");
        std::fs::write(&cmd_shim, "@echo off\r\n").unwrap();
        assert_eq!(
            resolve_windows_executable_in_paths(
                &path_without_ext,
                &[],
                Some(".com;.exe;.bat;.cmd")
            ),
            Some(cmd_shim.clone())
        );

        let explicit_cmd = cmd_shim.to_string_lossy().into_owned();
        assert_eq!(
            resolve_windows_executable_in_paths(&explicit_cmd, &[], Some(".com;.exe;.bat;.cmd")),
            Some(cmd_shim)
        );
    }
}
