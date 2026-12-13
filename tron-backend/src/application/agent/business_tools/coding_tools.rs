mod chat_attachments;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{
    application::resource::ResourceService,
    domain::agent::{AgentRunContext, Tool, ToolError, ToolExecutionResult, ToolObservation},
};
use tron_i18n::t;

// Product-owned attachment publication. Generic file, command and terminal
// tools are leased from the official Framework capability pack.
pub(super) fn coding_domain_tools(resources: ResourceService) -> Vec<Arc<dyn Tool>> {
    chat_attachments::tools(resources)
}

pub(super) fn parse_tool_input<T: for<'de> Deserialize<'de>>(
    input: serde_json::Value,
    locale: &str,
) -> Result<T, ToolError> {
    serde_json::from_value(input).map_err(|error| {
        ToolError::ExecutionFailed(t!(
            "agent_runtime.tool.input.invalid",
            locale = locale,
            detail = error
        ))
    })
}

pub(super) fn json_observation<T: Serialize>(
    tool_name: &str,
    value: &T,
) -> Result<ToolExecutionResult, ToolError> {
    let output = serde_json::to_string(value)
        .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
    Ok(ToolExecutionResult::observation(ToolObservation {
        tool_name: tool_name.to_string(),
        output,
    }))
}

pub(super) fn resolve_path(
    context: &AgentRunContext,
    raw_path: &str,
) -> Result<PathBuf, ToolError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.path.required",
                locale = context.locale.as_str()
            )
            .into_owned(),
        ));
    }
    let path = expand_tilde(trimmed);
    let resolved = if path.is_absolute() {
        path
    } else {
        let cwd = default_cwd_for_context(context);
        if context.execution_scope.local_directory.is_some()
            && (!cwd.is_absolute() || !cwd.is_dir())
        {
            return Err(ToolError::ExecutionFailed(t!(
                "agent_runtime.tool.path.working_directory_unavailable",
                locale = context.locale.as_str(),
                path = cwd.display()
            )));
        }
        cwd.join(path)
    };
    ensure_allowed_path(context, resolved)
}

pub(super) fn authorized_directories(context: &AgentRunContext) -> Vec<PathBuf> {
    let roots = &context.execution_scope.allowed_local_directories;
    if roots.is_empty() {
        return context
            .execution_scope
            .local_directory
            .as_deref()
            .filter(|path| !path.trim().is_empty())
            .map(|path| vec![expand_tilde(path.trim())])
            .unwrap_or_default();
    }
    roots.iter().map(|root| expand_tilde(root)).collect()
}

fn ensure_allowed_path(context: &AgentRunContext, path: PathBuf) -> Result<PathBuf, ToolError> {
    let locale = context.locale.as_str();
    let candidate = canonicalize_existing_path(locale, &path)?;
    let allowed = authorized_directories(context)
        .into_iter()
        .map(|root| {
            if !root.is_absolute() {
                return Err(ToolError::ExecutionFailed(
                    t!(
                        "agent_runtime.tool.path.relative_allowed_directory",
                        locale = context.locale.as_str()
                    )
                    .into_owned(),
                ));
            }
            canonicalize_existing_path(locale, &root)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if allowed.iter().any(|root| candidate.starts_with(root)) {
        Ok(path)
    } else {
        Err(ToolError::ExecutionFailed(
            t!(
                "agent_runtime.tool.path.outside_allowed_directories",
                locale = locale
            )
            .into_owned(),
        ))
    }
}

fn canonicalize_existing_path(locale: &str, path: &Path) -> Result<PathBuf, ToolError> {
    let mut existing = path;
    let mut missing = Vec::new();
    while !existing.exists() {
        let Some(name) = existing.file_name() else {
            break;
        };
        missing.push(name.to_os_string());
        existing = existing.parent().ok_or_else(|| {
            ToolError::ExecutionFailed(
                t!(
                    "agent_runtime.tool.path.no_existing_parent",
                    locale = locale
                )
                .into_owned(),
            )
        })?;
    }
    let mut canonical = crate::shared::path::canonicalize(existing).map_err(|_| {
        ToolError::ExecutionFailed(
            t!("agent_runtime.tool.path.cannot_resolve", locale = locale).into_owned(),
        )
    })?;
    for segment in missing.iter().rev() {
        canonical.push(segment);
    }
    Ok(canonical)
}

pub(super) fn resolve_optional_directory(
    context: &AgentRunContext,
    raw_directory: Option<&str>,
) -> Result<Option<PathBuf>, ToolError> {
    match raw_directory
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        Some(value) => {
            let path = resolve_path(context, value)?;
            if !path.is_dir() {
                return Err(ToolError::ExecutionFailed(t!(
                    "agent_runtime.tool.path.directory_missing",
                    locale = context.locale.as_str(),
                    path = path.display()
                )));
            }
            Ok(Some(path))
        }
        None => {
            let default = default_cwd_for_context(context);
            if context.execution_scope.local_directory.is_some() {
                if !default.is_absolute() || !default.is_dir() {
                    return Err(ToolError::ExecutionFailed(t!(
                        "agent_runtime.tool.path.working_directory_unavailable",
                        locale = context.locale.as_str(),
                        path = default.display()
                    )));
                }
                Ok(Some(ensure_allowed_path(context, default)?))
            } else if default.is_dir() {
                Ok(Some(default))
            } else {
                Ok(None)
            }
        }
    }
}

pub(super) fn default_cwd_for_context(context: &AgentRunContext) -> PathBuf {
    context
        .execution_scope
        .local_directory
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(expand_tilde)
        .unwrap_or_else(default_cwd)
}

pub(super) fn default_cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

pub(super) fn expand_tilde(raw_path: &str) -> PathBuf {
    if let Some(rest) = raw_path.strip_prefix('~') {
        if rest.is_empty() {
            if let Some(home) = home_dir() {
                return home;
            }
        } else if rest.starts_with('/') || rest.starts_with('\\') {
            if let Some(home) = home_dir() {
                return home.join(rest.trim_start_matches(|ch| ch == '/' || ch == '\\'));
            }
        }
    }
    PathBuf::from(raw_path)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}
