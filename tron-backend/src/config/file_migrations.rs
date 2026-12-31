//! Ordered, idempotent schema migrations for `application.yaml`.
//!
//! Each step advances `configVersion` by one and only upgrades untouched legacy
//! defaults (compare-and-swap semantics) so explicit user overrides stay intact.

use std::{io::Write, path::Path};

use serde_yaml::{Mapping, Value};

use super::restrict_config_permissions;

pub(super) const CURRENT_CONFIG_VERSION: u32 = 3;

const LEGACY_DEFAULT_OUTPUT_TOKENS: u64 = 16_384;
const CURRENT_DEFAULT_OUTPUT_TOKENS: u64 = 65_536;
const LEGACY_COMPACTION_TRIGGER_BPS: u32 = 9_000;
const CURRENT_COMPACTION_TRIGGER_STR: &str = "85%";

const REMOVED_TOP_SECTIONS: &[&str] = &["auth"];
const REMOVED_RESOURCE_LIMIT_KEYS: &[&str] = &[
    "schemaMaxBytes",
    "maxDepth",
    "maxValidationErrors",
    "maxBinaries",
];
const REMOVED_MINERU_KEYS: &[&str] = &[
    "parseEndpoint",
    "backend",
    "parseMethod",
    "returnContentList",
];

type MigrationFn = fn(&mut Mapping) -> bool;

const MIGRATIONS: &[(u32, MigrationFn)] = &[
    (1, migrate_v0_to_v1),
    (2, migrate_v1_to_v2),
    (3, migrate_v2_to_v3),
];

/// Inspect raw YAML content and run any pending schema migrations up to
/// `CURRENT_CONFIG_VERSION`. Returns `Some(migrated_yaml)` when the document
/// was upgraded (and persists atomically to `path` on a best-effort basis).
pub(super) fn migrate_yaml_content(content: &str, path: &Path) -> Option<String> {
    let mut doc = serde_yaml::from_str::<Value>(content).ok()?;
    let mapping = doc.as_mapping_mut()?;

    let current_version = read_config_version(mapping);
    if current_version > CURRENT_CONFIG_VERSION {
        tracing::warn!(
            path = %path.display(),
            file_version = current_version,
            supported_version = CURRENT_CONFIG_VERSION,
            "application.yaml has a newer configVersion than this binary supports; skipping migration"
        );
        return None;
    }
    if current_version == CURRENT_CONFIG_VERSION {
        return None;
    }

    let mut applied_steps = Vec::new();
    for &(target_version, step) in MIGRATIONS {
        if current_version < target_version {
            let mutated = step(mapping);
            applied_steps.push((target_version, mutated));
        }
    }

    set_config_version_at_top(mapping, CURRENT_CONFIG_VERSION);

    let next_yaml = serde_yaml::to_string(&doc).ok()?;
    // Validate against the typed config schema before writing back to disk.
    if super::AppConfigFile::from_content(&next_yaml, path).is_err() {
        tracing::warn!(
            path = %path.display(),
            from = current_version,
            to = CURRENT_CONFIG_VERSION,
            "migrated application.yaml failed schema validation; keeping original file"
        );
        return None;
    }

    if let Err(error) = write_yaml_atomically(path, &next_yaml) {
        tracing::warn!(
            path = %path.display(),
            from = current_version,
            to = CURRENT_CONFIG_VERSION,
            %error,
            "failed to persist migrated application.yaml; using upgraded values in memory"
        );
    } else {
        tracing::info!(
            path = %path.display(),
            from = current_version,
            to = CURRENT_CONFIG_VERSION,
            steps = ?applied_steps,
            "migrated application.yaml to latest configVersion"
        );
    }

    Some(next_yaml)
}

fn read_config_version(mapping: &Mapping) -> u32 {
    mapping
        .get(Value::String("configVersion".into()))
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(0)
}

fn set_config_version_at_top(mapping: &mut Mapping, version: u32) {
    let key = Value::String("configVersion".into());
    mapping.remove(&key);
    let mut reordered = Mapping::with_capacity(mapping.len() + 1);
    reordered.insert(key, Value::Number(version.into()));
    for (k, v) in std::mem::take(mapping) {
        reordered.insert(k, v);
    }
    *mapping = reordered;
}

fn write_yaml_atomically(path: &Path, content: &str) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let parent = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(content.as_bytes())?;
    file.persist(path).map_err(|error| error.error)?;
    restrict_config_permissions(path);
    Ok(())
}

/// v0 -> v1:
/// - Upgrade untouched legacy `modelInvocation.defaultOutputTokens` (`16384` -> `65536`)
/// - Upgrade untouched legacy `shortTermMemory.compaction.triggerRatio` (`90%` / `9000` -> `"85%"`)
/// - Remove legacy obsolete sections/keys that have no runtime consumer
fn migrate_v0_to_v1(root: &mut Mapping) -> bool {
    let mut changed = false;

    // 1. modelInvocation.defaultOutputTokens: 16384 -> 65536
    if let Some(model_invocation) = root
        .get_mut(Value::String("modelInvocation".into()))
        .and_then(Value::as_mapping_mut)
    {
        let key = Value::String("defaultOutputTokens".into());
        if model_invocation.get(&key).and_then(Value::as_u64) == Some(LEGACY_DEFAULT_OUTPUT_TOKENS)
        {
            model_invocation.insert(key, Value::Number(CURRENT_DEFAULT_OUTPUT_TOKENS.into()));
            changed = true;
        }
    }

    // 2. shortTermMemory.compaction.triggerRatio (or legacy triggerRatioBps): 90% -> "85%"
    if let Some(compaction) = root
        .get_mut(Value::String("shortTermMemory".into()))
        .and_then(Value::as_mapping_mut)
        .and_then(|stm| stm.get_mut(Value::String("compaction".into())))
        .and_then(Value::as_mapping_mut)
    {
        let ratio_key = Value::String("triggerRatio".into());
        let legacy_bps_key = Value::String("triggerRatioBps".into());
        if compaction
            .get(&ratio_key)
            .is_some_and(is_legacy_ninety_percent)
        {
            compaction.insert(
                ratio_key,
                Value::String(CURRENT_COMPACTION_TRIGGER_STR.into()),
            );
            changed = true;
        } else if compaction
            .get(&legacy_bps_key)
            .is_some_and(is_legacy_ninety_percent)
        {
            compaction.remove(&legacy_bps_key);
            compaction.insert(
                ratio_key,
                Value::String(CURRENT_COMPACTION_TRIGGER_STR.into()),
            );
            changed = true;
        }
    }

    // 3. Prune obsolete sections/keys without touching active settings.
    for section in REMOVED_TOP_SECTIONS {
        if root.remove(Value::String((*section).into())).is_some() {
            changed = true;
        }
    }
    if let Some(limits) = root
        .get_mut(Value::String("resource".into()))
        .and_then(Value::as_mapping_mut)
        .and_then(|res| res.get_mut(Value::String("limits".into())))
        .and_then(Value::as_mapping_mut)
    {
        for key in REMOVED_RESOURCE_LIMIT_KEYS {
            if limits.remove(Value::String((*key).into())).is_some() {
                changed = true;
            }
        }
    }
    if let Some(mineru) = root
        .get_mut(Value::String("mineru".into()))
        .and_then(Value::as_mapping_mut)
    {
        for key in REMOVED_MINERU_KEYS {
            if mineru.remove(Value::String((*key).into())).is_some() {
                changed = true;
            }
        }
    }

    changed
}

/// v1 -> v2:
/// - Remove deprecated plaintext `variableCrypto` section (master key now lives
///   in the OS keychain or `TRON_MASTER_KEY`).
fn migrate_v1_to_v2(root: &mut Mapping) -> bool {
    root.remove(Value::String("variableCrypto".into())).is_some()
}

/// v2 -> v3:
/// - Remove dead keys with no runtime consumer. (`systemAgents` is intentionally
///   migrated in `app.rs` so custom values are preserved in `framework.external-agent`.)
fn migrate_v2_to_v3(root: &mut Mapping) -> bool {
    let mut changed = false;
    let remove_nested = |root: &mut Mapping, path: &[&str]| -> bool {
        let Some((last, parents)) = path.split_last() else {
            return false;
        };
        let mut current = &mut *root;
        for segment in parents {
            let Some(next) = current
                .get_mut(Value::String((*segment).into()))
                .and_then(Value::as_mapping_mut)
            else {
                return false;
            };
            current = next;
        }
        current.remove(Value::String((*last).into())).is_some()
    };
    for path in [
        &["modelInvocation", "embedding", "maxBatchTokens"][..],
        &["modelInvocation", "verification"][..],
        &["httpClients", "default"][..],
        &["httpClients", "documentParsing"][..],
        &["shortTermMemory", "context", "providers", "checkpoint"][..],
        &["shortTermMemory", "context", "providers", "working"][..],
        &["shortTermMemory", "compaction", "autoEnabled"][..],
        &["shortTermMemory", "goalLoop"][..],
    ] {
        changed |= remove_nested(root, path);
    }
    if root
        .get(Value::String("httpClients".into()))
        .and_then(Value::as_mapping)
        .is_some_and(Mapping::is_empty)
    {
        root.remove(Value::String("httpClients".into()));
        changed = true;
    }
    changed
}

fn is_legacy_ninety_percent(value: &Value) -> bool {
    if let Some(num) = value.as_u64() {
        return num == u64::from(LEGACY_COMPACTION_TRIGGER_BPS);
    }
    if let Some(text) = value.as_str() {
        let trimmed = text.trim();
        if let Some(percent_str) = trimmed.strip_suffix('%') {
            if let Ok(parsed) = percent_str.trim().parse::<f64>() {
                return (parsed - 90.0).abs() < 1e-6;
            }
        } else if let Ok(bps) = trimmed.parse::<u32>() {
            return bps == LEGACY_COMPACTION_TRIGGER_BPS;
        }
    }
    false
}
