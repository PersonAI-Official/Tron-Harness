//! Optional pack-owned platform internal agents (`tron/agents.json`).
//!
//! A capability pack may declare up to eight dedicated internal agents. Their
//! final codes are namespaced by pack id (`pack-<packId>-<code>`), their lifecycle
//! follows pack enable/disable/uninstall, and an isolated pack's tools/skills do
//! not leak into other agents' broad `AllTools` selection.
use super::*;
use crate::application::capability::{CapabilityResourceKind, category_owned_by_pack};
use crate::domain::agent::{McpAccessMode, PlatformInternalAgentConfig, ToolAssignmentMode};
use eliteforge_agent_capability_runtime::CapabilityPackManifest;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const RESOURCE_PATH: &str = "tron/agents.json";
const MAX_AGENTS: usize = 8;
const MAX_DECLARED_CODE_LEN: usize = 32;
const MAX_FINAL_AGENT_CODE_LEN: usize = 64;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const PACK_AGENT_CODE_PREFIX: &str = "pack-";

fn default_true() -> bool {
    true
}

/// Parsed `tron/agents.json` contribution.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackAgentsContribution {
    pub version: u32,
    #[serde(default = "default_true")]
    pub isolate_pack_capabilities: bool,
    #[serde(default)]
    pub agents: Vec<PackAgentDeclaration>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackAgentDeclaration {
    pub code: String,
    pub name: BTreeMap<String, String>,
    #[serde(default)]
    pub description: BTreeMap<String, String>,
    #[serde(default)]
    pub role_prompt: String,
    #[serde(default)]
    pub group_name: Option<String>,
    #[serde(default = "default_true")]
    pub bind_pack_tools: bool,
    #[serde(default = "default_true")]
    pub bind_pack_mcp: bool,
    #[serde(default = "default_true")]
    pub bind_pack_skills: bool,
}

/// Public projection consumed by the capability surfaces catalog and detail UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityPackAgentInfo {
    /// Final, globally unique platform agent code.
    pub code: String,
    pub name: BTreeMap<String, String>,
    pub description: BTreeMap<String, String>,
    pub group_name: Option<String>,
    pub role_prompt: String,
    pub bind_pack_tools: bool,
    pub bind_pack_mcp: bool,
    pub bind_pack_skills: bool,
}

use crate::application::agent::management::pack_agents::{
    PackAgentIsolation, replace_pack_agent_isolation,
};

/// Stable final agent code. `pack.<packId>.<code>` is sanitized to the platform
/// agent-code charset and bounded to 64 characters (hash suffix when truncated).
pub(crate) fn final_agent_code(pack_id: &str, code: &str) -> String {
    let raw = format!("pack.{pack_id}.{code}");
    let sanitized: String = raw
        .chars()
        .map(|ch| {
            let lowered = ch.to_ascii_lowercase();
            if lowered.is_ascii_lowercase()
                || lowered.is_ascii_digit()
                || lowered == '-'
                || lowered == '_'
            {
                lowered
            } else {
                '-'
            }
        })
        .collect();
    if sanitized.len() <= MAX_FINAL_AGENT_CODE_LEN {
        return sanitized;
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(sanitized.as_bytes());
    let short: String = digest[..4]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let prefix: String = sanitized
        .chars()
        .take(MAX_FINAL_AGENT_CODE_LEN - short.len() - 1)
        .collect();
    format!("{prefix}-{short}")
}

fn valid_declared_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= MAX_DECLARED_CODE_LEN
        && code
            .bytes()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'-' || ch == b'_')
}

fn non_empty(map: &BTreeMap<String, String>, locale: &str, limit: usize) -> Result<String, String> {
    let value = map.get(locale).map(String::as_str).unwrap_or("").trim();
    if value.is_empty() {
        return Err(format!("{locale} text is required"));
    }
    if value.chars().count() > limit {
        return Err(format!("{locale} text exceeds {limit} characters"));
    }
    if value.chars().any(char::is_control) {
        return Err(format!("{locale} text contains control characters"));
    }
    Ok(value.to_owned())
}

fn validate_contribution(contribution: &PackAgentsContribution) -> Result<(), String> {
    if contribution.version != 1 {
        return Err("unsupported tron/agents.json version (expected 1)".into());
    }
    if contribution.agents.len() > MAX_AGENTS {
        return Err(format!(
            "tron/agents.json may declare at most {MAX_AGENTS} agents"
        ));
    }
    let mut declared = BTreeSet::new();
    for agent in &contribution.agents {
        let code = agent.code.as_str();
        if !valid_declared_code(code) || code != code.trim() {
            return Err(format!(
                "invalid agent code `{code}`: expected lowercase letters, digits, '-' or '_' (max {MAX_DECLARED_CODE_LEN})"
            ));
        }
        if !declared.insert(code.to_owned()) {
            return Err(format!("duplicate agent code `{code}` in tron/agents.json"));
        }
        // `non_empty` already rejects missing/blank/overlong/control text for
        // both required locales.
        non_empty(&agent.name, "zh-CN", 100).map_err(|e| format!("agent {code} name: {e}"))?;
        non_empty(&agent.name, "en-US", 100).map_err(|e| format!("agent {code} name: {e}"))?;
        if !agent.description.is_empty() {
            for locale in ["zh-CN", "en-US"] {
                non_empty(&agent.description, locale, 200)
                    .map_err(|e| format!("agent {code} description: {e}"))?;
            }
        }
        if agent.role_prompt.len() > 65_536 {
            return Err(format!("agent {code} rolePrompt exceeds 65536 characters"));
        }
        if let Some(group) = agent.group_name.as_deref() {
            let trimmed = group.trim();
            if trimmed.chars().count() > 60 || trimmed.chars().any(char::is_control) {
                return Err(format!("agent {code} groupName is invalid"));
            }
        }
    }
    Ok(())
}

fn read_contribution_file(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<Option<PackAgentsContribution>, String> {
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == RESOURCE_PATH)
    {
        return Ok(None);
    }
    let root = crate::shared::path::canonicalize(path).map_err(|e| e.to_string())?;
    let file =
        crate::shared::path::canonicalize(path.join(RESOURCE_PATH)).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) {
        return Err("agent resource escapes capability package".into());
    }
    let metadata = fs::metadata(&file).map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("tron/agents.json is not a regular file".into());
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err("tron/agents.json exceeds 256 KiB".into());
    }
    let bytes = fs::read(&file).map_err(|e| e.to_string())?;
    let contribution: PackAgentsContribution =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid {RESOURCE_PATH}: {e}"))?;
    validate_contribution(&contribution)?;
    Ok(Some(contribution))
}

fn description_map(agent: &PackAgentDeclaration) -> BTreeMap<String, String> {
    if agent.description.is_empty() {
        agent.name.clone()
    } else {
        agent.description.clone()
    }
}

/// Catalog-facing projection: final namespaced codes plus localized labels.
pub(crate) fn read_agent_infos(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<Vec<CapabilityPackAgentInfo>, String> {
    let Some(contribution) = read_contribution_file(path, manifest)? else {
        return Ok(Vec::new());
    };
    Ok(contribution
        .agents
        .into_iter()
        .map(|agent| CapabilityPackAgentInfo {
            code: final_agent_code(&manifest.id, &agent.code),
            description: description_map(&agent),
            name: agent.name,
            group_name: agent
                .group_name
                .map(|group| group.trim().to_owned())
                .filter(|group| !group.is_empty()),
            role_prompt: agent.role_prompt.clone(),
            bind_pack_tools: agent.bind_pack_tools,
            bind_pack_mcp: agent.bind_pack_mcp,
            bind_pack_skills: agent.bind_pack_skills,
        })
        .collect())
}

/// Validate a pack's agent contribution before installation commits. Rejects
/// final-code collisions against existing platform agents (built-in, assistant,
/// other packs) as well as duplicates inside the contribution.
pub(super) fn validate_pack_agent_import(
    path: &Path,
    manifest: &CapabilityPackManifest,
    management: Option<&crate::application::agent::AgentManagementService>,
    resources: Option<&crate::application::capability::CapabilityResources>,
) -> Result<(), String> {
    let Some(contribution) = read_contribution_file(path, manifest)? else {
        return Ok(());
    };
    if contribution.agents.is_empty() {
        return Ok(());
    }
    let mut finals = BTreeSet::new();
    for agent in &contribution.agents {
        let code = final_agent_code(&manifest.id, &agent.code);
        if !finals.insert(code.clone()) {
            return Err(format!(
                "agent code `{code}` collides with another agent declared by pack `{}`",
                manifest.id
            ));
        }
    }
    let Some(management) = management else {
        return Ok(());
    };
    let existing: BTreeSet<String> = management
        .platform_internal_agent_codes()
        .map_err(|error| format!("could not read platform agents: {error:?}"))?
        .into_iter()
        .collect();
    let owned: BTreeSet<String> = resources
        .map(|resources| {
            resources
                .list()
                .unwrap_or_default()
                .into_iter()
                .filter(|resource| {
                    resource.kind == CapabilityResourceKind::Agent
                        && resource.pack_id == manifest.id
                })
                .map(|resource| resource.code)
                .collect()
        })
        .unwrap_or_default();
    for code in &finals {
        if existing.contains(code) && !owned.contains(code) {
            return Err(format!(
                "agent code `{code}` conflicts with an existing platform agent; choose another declared code or pack id"
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct DesiredPackAgent {
    pack_id: String,
    enabled: bool,
    info: CapabilityPackAgentInfo,
    declared: PackAgentDeclaration,
}

fn preferred(map: &BTreeMap<String, String>, fallback: &str) -> String {
    map.get("zh-CN")
        .or_else(|| map.get("en-US"))
        .cloned()
        .unwrap_or_else(|| fallback.to_owned())
}

/// Tool categories owned by the pack: the default `pack.<id>` plus any category
/// explicitly declared by the pack's manifest tools.
fn pack_tool_categories(
    manifest: &CapabilityPackManifest,
    management: Option<&crate::application::agent::AgentManagementService>,
) -> BTreeSet<String> {
    let mut categories = BTreeSet::from([format!("pack.{}", manifest.id)]);
    for entry in &manifest.tools {
        if let Some(category) = &entry.category {
            if category_owned_by_pack(&manifest.id, &category.code) {
                categories.insert(category.code.clone());
            }
        }
    }
    if let Some(management) = management {
        let locale = tron_i18n::DEFAULT_LOCALE.as_str();
        for tool in management.list_tools(None, None, locale) {
            if tool.source.pack_id.as_deref() == Some(manifest.id.as_str())
                && let Some(category) = tool.category
                && category_owned_by_pack(&manifest.id, &category.code)
            {
                categories.insert(category.code);
            }
        }
    }
    categories
}

fn build_config(
    desired: &DesiredPackAgent,
    manifest: &CapabilityPackManifest,
    management: Option<&crate::application::agent::AgentManagementService>,
    existing: Option<&PlatformInternalAgentConfig>,
) -> PlatformInternalAgentConfig {
    let name = preferred(&desired.info.name, &desired.info.code);
    let description = preferred(&desired.info.description, &desired.info.code);
    let role_prompt = desired.declared.role_prompt.clone();
    let group_name = desired
        .declared
        .group_name
        .as_deref()
        .map(str::trim)
        .filter(|group| !group.is_empty())
        .map(str::to_owned);
    // Once created, a pack agent's policy belongs to the user: manual edits to
    // assignment mode, categories/tools/servers, budgets, candidate models,
    // avatar and native scheme must survive every reconcile. The manifest keeps
    // owning identity text and the pack's enabled lifecycle state.
    if let Some(current) = existing {
        return PlatformInternalAgentConfig {
            enabled: desired.enabled,
            name,
            description,
            role_prompt,
            group_name,
            ..current.clone()
        };
    }
    let categories: Vec<String> = if desired.declared.bind_pack_tools {
        pack_tool_categories(manifest, management)
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    let servers: Vec<String> = if desired.declared.bind_pack_mcp {
        manifest.mcp.iter().map(|mcp| mcp.id.clone()).collect()
    } else {
        Vec::new()
    };
    PlatformInternalAgentConfig {
        enabled: desired.enabled,
        agent_code: desired.info.code.clone(),
        name,
        description,
        role_prompt,
        avatar_id: "robot".into(),
        group_name,
        candidate_model_codes: Vec::new(),
        tool_assignment_mode: if desired.declared.bind_pack_tools {
            ToolAssignmentMode::SelectedCategories
        } else {
            ToolAssignmentMode::SelectedTools
        },
        selected_category_codes: categories,
        mcp_access_mode: if desired.declared.bind_pack_mcp {
            McpAccessMode::SelectedServers
        } else {
            McpAccessMode::Disabled
        },
        max_steps: 0,
        max_tool_calls: 0,
        max_parallel_tool_calls: 10,
        selected_tool_codes: Vec::new(),
        selected_server_codes: servers,
        native_tool_scheme_code: None,
    }
}

/// Reconcile pack-owned platform internal agents and pack skill ownership.
///
/// Called from `reconcile_capability_resources` with the verified installed pack
/// list. Upserts declared agents (enabled follows pack activity), deletes agents
/// whose pack/declaration disappeared, and rebinds pack skills.
pub(super) fn reconcile(
    host: &FrameworkHost,
    installed: &[eliteforge_agent_capability_runtime::InstalledCapabilityPack],
) -> Result<(), String> {
    // Latest installed version per pack, mirroring capability reconciliation.
    let mut latest: BTreeMap<
        String,
        &eliteforge_agent_capability_runtime::InstalledCapabilityPack,
    > = BTreeMap::new();
    for pack in installed {
        match latest.get(&pack.manifest.id) {
            Some(current) if current.manifest.version >= pack.manifest.version => {}
            _ => {
                latest.insert(pack.manifest.id.clone(), pack);
            }
        }
    }

    let mut desired: BTreeMap<String, DesiredPackAgent> = BTreeMap::new();
    let mut isolation: BTreeMap<String, PackAgentIsolation> = BTreeMap::new();
    let mut manifests: BTreeMap<String, &CapabilityPackManifest> = BTreeMap::new();
    for (pack_id, pack) in &latest {
        let Some(contribution) = read_contribution_file(&pack.path, &pack.manifest)
            .map_err(|error| format!("pack `{pack_id}`: {error}"))?
        else {
            continue;
        };
        manifests.insert(pack_id.clone(), &pack.manifest);
        let enabled = host.is_pack_active(pack_id);
        let mut agent_codes = BTreeSet::new();
        for declared in &contribution.agents {
            let code = final_agent_code(pack_id, &declared.code);
            if let Some(other) = desired.get(&code) {
                return Err(format!(
                    "agent code `{code}` declared by pack `{pack_id}` conflicts with pack `{}`",
                    other.pack_id
                ));
            }
            agent_codes.insert(code.clone());
            let info = CapabilityPackAgentInfo {
                code: code.clone(),
                name: declared.name.clone(),
                description: description_map(declared),
                group_name: declared
                    .group_name
                    .as_deref()
                    .map(str::trim)
                    .filter(|group| !group.is_empty())
                    .map(str::to_owned),
                role_prompt: declared.role_prompt.clone(),
                bind_pack_tools: declared.bind_pack_tools,
                bind_pack_mcp: declared.bind_pack_mcp,
                bind_pack_skills: declared.bind_pack_skills,
            };
            desired.insert(
                code,
                DesiredPackAgent {
                    pack_id: pack_id.clone(),
                    enabled,
                    info,
                    declared: declared.clone(),
                },
            );
        }
        isolation.insert(
            pack_id.clone(),
            PackAgentIsolation {
                isolated: contribution.isolate_pack_capabilities,
                agents: agent_codes,
            },
        );
    }

    // Register isolation before any early return so tool authority sees it even
    // when no management service is bound in this process.
    replace_pack_agent_isolation(isolation);

    let Some(management) = host.0.agent_management.get() else {
        return Ok(());
    };
    let existing_configs = management
        .platform_internal_agent_configs_for_reconcile()
        .map_err(|error| format!("could not read platform agents: {error:?}"))?;
    let existing_codes: BTreeSet<String> = management
        .platform_internal_agent_codes()
        .map_err(|error| format!("could not read platform agents: {error:?}"))?
        .into_iter()
        .collect();
    let owned_agents: BTreeMap<String, String> = host
        .0
        .capability_resources
        .get()
        .map(|resources| {
            resources
                .list()
                .unwrap_or_default()
                .into_iter()
                .filter(|resource| resource.kind == CapabilityResourceKind::Agent)
                .map(|resource| (resource.code, resource.pack_id))
                .collect()
        })
        .unwrap_or_default();

    // Collision preflight before mutating anything. Only an ownership row
    // proves a pre-existing `pack-` config belongs to this pack; a config
    // without an ownership record must never be silently taken over.
    for (code, agent) in &desired {
        if existing_codes.contains(code) {
            match owned_agents.get(code) {
                Some(owner) if owner == &agent.pack_id => {}
                Some(_) => {
                    return Err(format!(
                        "agent code `{code}` from pack `{}` conflicts with an agent owned by another capability pack",
                        agent.pack_id
                    ));
                }
                None => {
                    return Err(format!(
                        "agent code `{code}` from pack `{}` conflicts with an existing platform agent",
                        agent.pack_id
                    ));
                }
            }
        }
    }

    // Remove agents whose pack/declaration disappeared. Pack-owned agent codes
    // live under the reserved `pack-` prefix.
    for config in &existing_configs {
        // Never delete a pre-existing, user-created agent that merely happens
        // to use the reserved prefix; only capability-pack-owned rows may be
        // reconciled away.
        if config.agent_code.starts_with(PACK_AGENT_CODE_PREFIX)
            && owned_agents.contains_key(&config.agent_code)
            && !desired.contains_key(&config.agent_code)
            && let Err(error) = management.delete_pack_internal_agent_config(&config.agent_code)
        {
            return Err(format!(
                "could not remove stale pack agent `{}`: {error:?}",
                config.agent_code
            ));
        }
    }

    for (code, agent) in &desired {
        let existing = existing_configs
            .iter()
            .find(|config| config.agent_code == *code);
        let manifest = manifests
            .get(&agent.pack_id)
            .copied()
            .ok_or_else(|| format!("missing manifest for pack `{}`", agent.pack_id))?;
        let config = build_config(agent, manifest, Some(management), existing);
        management
            .upsert_pack_internal_agent_config(&config)
            .map_err(|error| format!("could not reconcile pack agent `{code}`: {error:?}"))?;
    }

    // Ownership rows: agent code -> pack id.
    let owners: BTreeMap<String, String> = desired
        .iter()
        .map(|(code, agent)| (code.clone(), agent.pack_id.clone()))
        .collect();
    if let Some(resources) = host.0.capability_resources.get() {
        resources.retain_kind(CapabilityResourceKind::Agent, &owners)?;
        for (code, agent) in &desired {
            resources.register(&[crate::application::capability::CapabilityResource {
                pack_id: agent.pack_id.clone(),
                kind: CapabilityResourceKind::Agent,
                code: code.clone(),
                available: agent.enabled,
            }])?;
        }
    }

    // Bind pack skills to pack agents (and, when not isolated, to all platform
    // agents to preserve the legacy global auto-inheritance behavior).
    if let Some(skills) = host.0.skill_registry.get() {
        let registry_skills = skills
            .list_registry(crate::domain::skill::RegistrySkillListQuery { search: None })
            .map_err(|error| format!("could not list skills: {error:?}"))?;
        let all_agents: Vec<String> = if desired.is_empty() {
            Vec::new()
        } else {
            management
                .platform_internal_agent_codes()
                .unwrap_or_default()
        };
        for (pack_id, pack_manifest) in &manifests {
            // A disabled pack's skills are unavailable (transition clears the
            // grants). Rebinding them would fail with SkillError::Unavailable;
            // a later enable reconciles again once availability is restored.
            if !host.is_pack_active(pack_id) {
                continue;
            }
            let Some(contribution) = read_contribution_file(&latest[pack_id].path, pack_manifest)
                .map_err(|error| format!("pack `{pack_id}`: {error}"))?
            else {
                continue;
            };
            let isolate = contribution.isolate_pack_capabilities;
            let pack_agents: Vec<String> = desired
                .values()
                .filter(|agent| {
                    agent.pack_id == *pack_id
                        && contribution.agents.iter().any(|declared| {
                            final_agent_code(pack_id, &declared.code) == agent.info.code
                                && declared.bind_pack_skills
                        })
                })
                .map(|agent| agent.info.code.clone())
                .collect();
            let pack_agent_codes: BTreeSet<String> = desired
                .values()
                .filter(|agent| agent.pack_id == *pack_id)
                .map(|agent| agent.info.code.clone())
                .collect();
            if pack_agents.is_empty() && (isolate || pack_agent_codes.is_empty()) {
                continue;
            }
            let skill_opt_out: BTreeSet<String> = desired
                .values()
                .filter(|agent| {
                    agent.pack_id == *pack_id
                        && contribution.agents.iter().any(|declared| {
                            final_agent_code(pack_id, &declared.code) == agent.info.code
                                && !declared.bind_pack_skills
                        })
                })
                .map(|agent| agent.info.code.clone())
                .collect();
            for skill in registry_skills
                .iter()
                .filter(|skill| skill.provider_pack_id.as_deref() == Some(pack_id.as_str()))
            {
                // Rows are tombstones: a disabled assignment records an
                // explicit user deselection and must not be re-enabled by
                // reconcile. Only agents with no row at all (new agents) still
                // inherit a non-isolated pack's skills automatically.
                let assigned_rows = skills
                    .skill_assignment_agents(&skill.skill_name)
                    .unwrap_or_default();
                let mut agents: BTreeSet<String> = skills
                    .skill_agents(&skill.skill_name)
                    .unwrap_or_default()
                    .into_iter()
                    .collect();
                agents.extend(pack_agents.iter().cloned());
                if !isolate {
                    agents.extend(
                        all_agents
                            .iter()
                            .filter(|code| {
                                !skill_opt_out.contains(*code) && !assigned_rows.contains(*code)
                            })
                            .cloned(),
                    );
                }
                let mut list: Vec<String> = agents.into_iter().collect();
                list.sort();
                if let Err(error) = skills.replace_skill_agents(&skill.skill_name, &list) {
                    tracing::warn!(
                        %error,
                        pack = %pack_id,
                        skill = %skill.skill_name,
                        "capability pack skill could not be bound to pack agents"
                    );
                }
            }
        }
    }
    Ok(())
}
