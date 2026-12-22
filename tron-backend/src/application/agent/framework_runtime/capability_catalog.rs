use serde::Serialize;

#[path = "capability_contents.rs"]
mod contents;
use contents::{CapabilityContentInfo, builtin_contents, installed_contents};

#[path = "capability_readme.rs"]
mod readme;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityPackInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub cua_driver_sdk_version: Option<String>,
    pub description: String,
    pub readme: Option<String>,
    pub provider: String,
    pub updated_at: Option<String>,
    pub effective: bool,
    pub last_error: Option<String>,
    pub configurable: bool,
    /// Stable classification. `provider` is localized for display, so it must
    /// not be compared with the literal "External".
    pub builtin: bool,
    pub kind: String,
    pub category: Option<String>,
    pub contents: Vec<CapabilityContentInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionImplementationInfo {
    pub implementation_id: String,
    pub extension_point: String,
    pub raw_extension_point: String,
    pub extension_name: String,
    pub implementation: String,
    pub description: String,
    pub provider_pack_id: String,
    pub provider_pack_name: String,
    pub provider: String,
    pub provider_pack_exists: bool,
    pub provider_pack_configurable: bool,
    pub selection_mode: ExtensionSelectionMode,
    pub status: ExtensionImplementationStatus,
    pub pack_enabled: bool,
    pub can_toggle: bool,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum ExtensionSelectionMode {
    MultipleOptional,
    SingleRequired,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub enum ExtensionImplementationStatus {
    Effective,
    Disabled,
    PackDisabled,
    Required,
}

pub fn installed_capability_packs(
    root: &std::path::Path,
    locale: &str,
) -> Result<Vec<CapabilityPackInfo>, String> {
    query_installed_capability_packs(root, locale, true, None)
}

type InstalledManifest = (
    semver::Version,
    std::path::PathBuf,
    eliteforge_agent_capability_runtime::CapabilityPackManifest,
);

/// Read installed manifests without re-validating every payload file.
///
/// `CapabilityPackManager::installed` verifies checksums and signatures for the
/// whole package tree on each call, which costs seconds for binary packs. Listing
/// only needs the manifest; runtime selection and installation still verify
/// through `CapabilityPackManager`.
pub(super) fn latest_installed_manifests(
    root: &std::path::Path,
) -> Result<Vec<InstalledManifest>, String> {
    let root = root.join("packs");
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut latest = std::collections::BTreeMap::<String, InstalledManifest>::new();
    for package in std::fs::read_dir(&root).map_err(|error| error.to_string())? {
        let package = package.map_err(|error| error.to_string())?;
        if !package
            .file_type()
            .map_err(|error| error.to_string())?
            .is_dir()
        {
            continue;
        }
        let versions = package.path().join("versions");
        if !versions.exists() {
            continue;
        }
        for version in std::fs::read_dir(&versions).map_err(|error| error.to_string())? {
            let path = version.map_err(|error| error.to_string())?.path();
            if path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with('.'))
            {
                continue;
            }
            let bytes =
                std::fs::read(path.join("manifest.json")).map_err(|error| error.to_string())?;
            let manifest: eliteforge_agent_capability_runtime::CapabilityPackManifest =
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            manifest.validate().map_err(|error| error.to_string())?;
            let replace = latest
                .get(&manifest.id)
                .is_none_or(|(version, _, _)| manifest.version > *version);
            if replace {
                latest.insert(
                    manifest.id.clone(),
                    (manifest.version.clone(), path, manifest),
                );
            }
        }
    }
    Ok(latest.into_values().collect())
}

/// Read the latest installed manifest's `config_schema`, if any.
pub(super) fn installed_manifest_config_schema(
    root: &std::path::Path,
    id: &str,
) -> Result<Option<serde_json::Value>, String> {
    let schema = latest_installed_manifests(root)?
        .into_iter()
        .find(|(_, _, manifest)| manifest.id == id)
        .map(|(_, _, manifest)| manifest.config_schema)
        .filter(|schema| !schema.is_null());
    Ok(schema)
}

fn installed_upstream_sdk_version(
    path: &std::path::Path,
    manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest,
) -> Result<Option<String>, String> {
    if !crate::domain::computer_use::is_pack(&manifest.id)
        || !manifest
            .resources
            .iter()
            .any(|path| path == "upstream.json")
    {
        return Ok(None);
    }
    let bytes = std::fs::read(path.join("upstream.json")).map_err(|error| error.to_string())?;
    let upstream: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid computer-use upstream.json: {error}"))?;
    Ok(upstream
        .get("sdkVersion")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(str::to_owned))
}

pub fn capability_pack_installed(root: &std::path::Path, id: &str) -> bool {
    let versions = root.join("packs").join(id).join("versions");
    let Ok(entries) = std::fs::read_dir(versions) else {
        return false;
    };
    entries.flatten().any(|entry| {
        let path = entry.path();
        path.file_name()
            .is_none_or(|name| !name.to_string_lossy().starts_with('.'))
            && path.join("manifest.json").is_file()
    })
}

pub fn builtin_pack_plugin_ids(id: &str) -> &'static [&'static str] {
    contents::builtin_plugins(id)
}

pub fn query_installed_capability_packs(
    root: &std::path::Path,
    locale: &str,
    include_contents: bool,
    id: Option<&str>,
) -> Result<Vec<CapabilityPackInfo>, String> {
    query_installed_capability_packs_with_uninstalled(
        root,
        locale,
        include_contents,
        id,
        &std::collections::BTreeSet::new(),
    )
}

pub fn query_installed_capability_packs_with_uninstalled(
    root: &std::path::Path,
    locale: &str,
    include_contents: bool,
    id: Option<&str>,
    uninstalled_builtins: &std::collections::BTreeSet<String>,
) -> Result<Vec<CapabilityPackInfo>, String> {
    let mut packs: Vec<CapabilityPackInfo> = capability_pack_entries(include_contents, id, locale)
        .into_iter()
        .filter(|pack| !uninstalled_builtins.contains(&pack.id))
        .collect();
    // Built-in pack labels are stable resource keys resolved with the request
    // locale; installed pack metadata belongs to its provider.
    for pack in packs.iter_mut() {
        if let Some((name_key, description_key)) = builtin_pack_text_keys(&pack.id) {
            if !pack.name.is_empty() {
                pack.name = tron_i18n::translate(locale, name_key).into_owned();
            }
            if !pack.description.is_empty() {
                pack.description = tron_i18n::translate(locale, description_key).into_owned();
            }
        }
    }
    for pack in packs.iter_mut().filter(|_| include_contents) {
        for item in pack
            .contents
            .iter_mut()
            .filter(|item| item.kind == "Plugin")
        {
            if let Some(name) = contents::plugin_display_name(&item.name, locale) {
                item.display_name = name.into();
            }
        }
        let descriptors = contents::builtin_tool_descriptors(&pack.id);
        for item in pack.contents.iter_mut().filter(|item| item.kind == "Tool") {
            if let Some(descriptor) = descriptors.iter().find(|d| d.call_name == item.name) {
                let display = descriptor.resolve_display();
                item.description = display.description;
                item.display_name = display.name;
            }
        }
    }
    // Imported metadata belongs to its provider; never translate by a colliding
    // built-in call name or activate a plugin merely to display its manifest.
    for (_, path, manifest) in latest_installed_manifests(root)?
        .into_iter()
        .filter(|(_, _, manifest)| id.is_none_or(|id| manifest.id == id))
    {
        let mut contents = if include_contents {
            installed_contents(&path, &manifest, locale)?
        } else {
            vec![]
        };
        for item in contents.iter_mut().filter(|item| item.kind == "Tool") {
            if let Some(entry) = manifest
                .tools
                .iter()
                .find(|entry| entry.descriptor.call_name == item.name)
            {
                let display = entry.descriptor.resolve_display();
                item.display_name = display.name;
                item.description = display.description;
            }
        }
        packs.push(CapabilityPackInfo {
            last_error: None,
            configurable: !manifest.config_schema.is_null(),
            cua_driver_sdk_version: installed_upstream_sdk_version(&path, &manifest)?,
            readme: if include_contents && id.is_some() {
                readme::installed_readme(&path, locale)?
            } else {
                None
            },
            contents,
            id: manifest.id,
            name: manifest.name,
            version: manifest.version.to_string(),
            description: tron_i18n::translate(
                locale,
                "agent_runtime.capability.imported_package_description",
            )
            .into_owned(),
            provider: tron_i18n::translate(locale, "agent_runtime.capability.external_provider")
                .into_owned(),
            updated_at: None,
            effective: false,
            builtin: false,
            kind: "capability".into(),
            category: None,
        });
    }
    Ok(packs)
}

/// Stable resource keys for a built-in capability pack label.
fn builtin_pack_text_keys(id: &str) -> Option<(&'static str, &'static str)> {
    Some(match id {
        "framework.external-agent" => (
            "agent_runtime.capability.pack.external_agent.name",
            "agent_runtime.capability.pack.external_agent.description",
        ),
        "framework.local-first" => (
            "agent_runtime.capability.pack.local_first.name",
            "agent_runtime.capability.pack.local_first.description",
        ),
        eliteforge_agent_capability_official_local_first::tools::AGENT_COLLABORATION_PACK => (
            "agent_runtime.capability.pack.agent_collaboration.name",
            "agent_runtime.capability.pack.agent_collaboration.description",
        ),
        eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID => (
            "agent_runtime.capability.pack.a2ui.name",
            "agent_runtime.capability.pack.a2ui.description",
        ),
        "framework.personai" => (
            "agent_runtime.capability.pack.personai.name",
            "agent_runtime.capability.pack.personai.description",
        ),
        eliteforge_agent_capability_official_development::PACK_ID => (
            "agent_runtime.capability.pack.development.name",
            "agent_runtime.capability.pack.development.description",
        ),
        eliteforge_agent_capability_official_remote_access::PACK_ID => (
            "agent_runtime.capability.pack.remote_access.name",
            "agent_runtime.capability.pack.remote_access.description",
        ),
        "tron.harness" => (
            "agent_runtime.capability.pack.tron_harness.name",
            "agent_runtime.capability.pack.tron_harness.description",
        ),
        "auto-routing" => (
            "agent_runtime.capability.pack.auto_routing.name",
            "agent_runtime.capability.pack.auto_routing.description",
        ),
        _ => return None,
    })
}

/// Canonical English category labels for built-in capability packs.
///
/// Registry categories use the same English labels, so shared buckets such as
/// `tools` and `development` merge instead of appearing twice.
fn builtin_pack_category(id: &str) -> Option<&'static str> {
    Some(match id {
        "framework.local-first" => "tools",
        "framework.external-agent"
        | eliteforge_agent_capability_official_local_first::tools::AGENT_COLLABORATION_PACK => {
            "agent collaboration"
        }
        eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID
        | eliteforge_agent_capability_official_development::PACK_ID
        | "tron.harness" => "development",
        "framework.personai"
        | eliteforge_agent_capability_official_remote_access::PACK_ID
        | "auto-routing" => "platform services",
        _ => return None,
    })
}

pub fn builtin_pack_categories() -> Vec<String> {
    [
        "tools",
        "agent collaboration",
        "development",
        "platform services",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

pub fn install_capability_pack(
    root: &std::path::Path,
    bytes: &[u8],
    policy: eliteforge_agent_capability_runtime::InstallPolicy,
    locale: &str,
) -> Result<CapabilityPackInfo, String> {
    use eliteforge_agent_capability_runtime::CapabilityPackManager;
    let manager = CapabilityPackManager::new(root).map_err(|error| error.to_string())?;
    let installed = manager
        .install_bytes(bytes, policy)
        .map_err(|error| error.to_string())?;
    let contents = installed_contents(&installed.path, &installed.manifest, locale)?;
    Ok(CapabilityPackInfo {
        last_error: None,
        configurable: !installed.manifest.config_schema.is_null(),
        cua_driver_sdk_version: installed_upstream_sdk_version(
            &installed.path,
            &installed.manifest,
        )?,
        readme: None,
        contents,
        id: installed.manifest.id,
        name: installed.manifest.name,
        version: installed.manifest.version.to_string(),
        description: tron_i18n::translate(
            locale,
            "agent_runtime.capability.imported_package_description",
        )
        .into_owned(),
        provider: tron_i18n::translate(locale, "agent_runtime.capability.external_provider")
            .into_owned(),
        updated_at: None,
        effective: false,
        builtin: false,
        kind: "capability".into(),
        category: None,
    })
}

pub fn capability_pack_catalog() -> Vec<CapabilityPackInfo> {
    capability_pack_entries(true, None, tron_i18n::DEFAULT_LOCALE.as_str())
}
fn capability_pack_entries(
    include_contents: bool,
    id: Option<&str>,
    locale: &str,
) -> Vec<CapabilityPackInfo> {
    [
        (
            "framework.external-agent",
            "External Agent",
            "External Agent Invocation and Session Bridge",
            "EliteForge",
            env!("TRON_FRAMEWORK_VERSION"),
            Some("2026-09-27"),
        ),
        (
            "framework.local-first",
            "Local First",
            "Scoped local tools, public web fetch and media reading",
            "EliteForge",
            env!("TRON_FRAMEWORK_VERSION"),
            Some("2026-12-21"),
        ),
        (
            eliteforge_agent_capability_official_local_first::tools::AGENT_COLLABORATION_PACK,
            "Agent Collaboration",
            "Named child-agent delegation and independent threads",
            "EliteForge",
            env!("TRON_FRAMEWORK_VERSION"),
            Some("2026-10-09"),
        ),
        (
            eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID,
            "A2UI Interfaces",
            "Optional interactive cards, forms, guidance and skills for A2UI v0.9.1 clients",
            "EliteForge",
            env!("TRON_FRAMEWORK_VERSION"),
            Some("2026-10-10"),
        ),
        (
            "framework.personai",
            "PersonAI",
            "Web search, image generation, task querying and AIGC detection with host credentials",
            "EliteForge",
            env!("TRON_FRAMEWORK_VERSION"),
            Some("2026-10-10"),
        ),
        (
            eliteforge_agent_capability_official_development::PACK_ID,
            "EliteForge Agent Development",
            "Framework and Agent UI development skills, including the Tron capability scaffold generator",
            "EliteForge",
            eliteforge_agent_capability_official_development::PACK_VERSION,
            Some("2026-11-12"),
        ),
        (
            eliteforge_agent_capability_official_remote_access::PACK_ID,
            "Remote Access",
            "Mobile pairing, short-lived access tokens and remote listener management for PersonAI products",
            "EliteForge",
            env!("TRON_FRAMEWORK_VERSION"),
            Some("2026-11-14"),
        ),
        (
            "auto-routing",
            "Auto Routing",
            "Provider-neutral automatic model routing policies",
            "EliteForge",
            env!("TRON_FRAMEWORK_VERSION"),
            Some("2026-12-21"),
        ),
        (
            "tron.harness",
            "Tron Harness",
            "Tron context, business tool policy and bundled theme / self-learning skills",
            "Tron",
            env!("CARGO_PKG_VERSION"),
            Some("2026-10-10"),
        ),
    ]
    .into_iter()
    .filter(|entry| id.is_none_or(|id| entry.0 == id))
    .map(
        |(id, name, description, provider, version, updated_at)| CapabilityPackInfo {
            last_error: None,
            configurable: super::host::host_pack_configuration::builtin_pack_configurable(id),
            contents: if include_contents {
                builtin_contents(id, locale)
            } else {
                vec![]
            },
            id: id.into(),
            name: name.into(),
            version: version.into(),
            cua_driver_sdk_version: None,
            description: description.into(),
            readme: if include_contents {
                readme::builtin_readme(id, locale)
            } else {
                None
            },
            provider: provider.into(),
            updated_at: updated_at.map(str::to_owned),
            effective: true,
            builtin: true,
            kind: "capability".into(),
            category: builtin_pack_category(id).map(str::to_owned),
        },
    )
    .collect()
}

pub fn capability_pack_catalog_with_state(
    enabled: &std::collections::BTreeMap<String, bool>,
) -> Vec<CapabilityPackInfo> {
    capability_pack_catalog()
        .into_iter()
        .map(|mut pack| {
            pack.effective = enabled.get(&pack.id).copied().unwrap_or(true);
            pack
        })
        .collect()
}

/// Normalize external capability contracts to the host extension point names.
pub fn normalize_extension_point(raw: &str) -> String {
    match raw {
        "framework.tool-provider" => "tool",
        "framework.tool-policy" => "tool-policy",
        "framework.skills" => "skill",
        "framework.context-provider"
        | "framework.context-contributor"
        | "framework.context-assembler"
        | "framework.context-budget"
        | "framework.context-reducer" => "context",
        "framework.conversation-store"
        | "framework.state-store"
        | "framework.interaction-store"
        | "context.summary-store"
        | "context.artifact-store" => "storage",
        "framework.chat-model" | "framework.model-selection" | "framework.model-discovery" => {
            "model"
        }
        "framework.event-sink"
        | "framework.tool-middleware"
        | "framework.run-middleware"
        | "framework.model-middleware"
        | "framework.lifecycle-hook" => "observe",
        "framework.agent-loop" => "runtime",
        "framework.external-agent" => "external-agent",
        other => other,
    }
    .to_owned()
}

fn extension_point_name(point: &str) -> &str {
    match point {
        "model" => "Model",
        "tool" => "Tool",
        "tool-policy" => "Tool Policy",
        "skill" => "Skill",
        "context" => "Context",
        "observe" => "Observe",
        "runtime" => "Runtime",
        "external-agent" => "External Agent",
        "storage" => "Storage",
        other => other,
    }
}

fn extension_point_selection_mode(point: &str) -> ExtensionSelectionMode {
    match point {
        "model" | "storage" => ExtensionSelectionMode::SingleRequired,
        _ => ExtensionSelectionMode::MultipleOptional,
    }
}

fn is_builtin_pack_id(id: &str) -> bool {
    matches!(
        id,
        "framework.external-agent"
            | "framework.local-first"
            | "framework.tool-pack.agent-collaboration"
            | "framework.a2ui"
            | "framework.personai"
            | "framework.remote-access"
            | "tron.harness"
            | "auto-routing"
    ) || id == eliteforge_agent_capability_official_development::PACK_ID
        || id == eliteforge_agent_capability_official_remote_access::PACK_ID
}

struct BuiltinExtension {
    implementation_id: &'static str,
    raw_extension_point: &'static str,
    extension_name: &'static str,
    implementation: &'static str,
    description: &'static str,
    description_key: Option<&'static str>,
    provider_pack_id: &'static str,
    provider: &'static str,
    provider_pack_exists: bool,
}

fn builtin_extension_rows() -> Vec<BuiltinExtension> {
    vec![
        BuiltinExtension {
            implementation_id: "framework.model.connection.tron",
            raw_extension_point: "framework.chat-model",
            extension_name: "Model",
            implementation: "TronChatModel",
            description: "Tron chat model connection",
            description_key: Some("capabilities.extension.model.connection.description"),
            provider_pack_id: "framework.model.connection.tron",
            provider: "Tron",
            provider_pack_exists: false,
        },
        BuiltinExtension {
            implementation_id: "framework.local.scoped.tools",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "ScopedLocalToolsPlugin",
            description: "Scoped local file, command and PTY tools",
            description_key: Some("capabilities.extension.tools.local_scoped.description"),
            provider_pack_id: "framework.local-first",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "tron.harness.tools",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "Tron HarnessTools",
            description: "Tron business tool provider",
            description_key: Some("capabilities.extension.tools.harness.description"),
            provider_pack_id: "tron.harness",
            provider: "Tron",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "tron.harness.tool-permissions",
            raw_extension_point: "framework.tool-policy",
            extension_name: "Tool Policy",
            implementation: "TronToolPolicy",
            description: "Platform tool permissions and risk approval",
            description_key: Some("capabilities.extension.tool_policy.description"),
            provider_pack_id: "tron.harness",
            provider: "Tron",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "tools.agents",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "AgentToolsPlugin",
            description: "Child-agent and independent thread tools",
            description_key: Some("capabilities.extension.tools.collaboration.description"),
            provider_pack_id: "framework.tool-pack.agent-collaboration",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "agent.a2ui",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "A2uiService",
            description: "Publish, expand and manage interactive surfaces",
            description_key: Some("capabilities.extension.tools.a2ui.description"),
            provider_pack_id: "framework.a2ui",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "framework.development.skills",
            raw_extension_point: "framework.skills",
            extension_name: "Skill",
            implementation: "EliteForge Agent Development Skills",
            description: "Embedded Framework integration, Agent UI integration and UI theme guidance",
            description_key: Some("capabilities.extension.skill.development.description"),
            provider_pack_id: eliteforge_agent_capability_official_development::PACK_ID,
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "agent.a2ui.skills",
            raw_extension_point: "framework.skills",
            extension_name: "Skill",
            implementation: "A2UI Guidance",
            description: "A2UI interface instructions and reference resources",
            description_key: Some("capabilities.extension.skill.a2ui.description"),
            provider_pack_id: "framework.a2ui",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "agent.a2ui.context",
            raw_extension_point: "framework.context-contributor",
            extension_name: "Context",
            implementation: "A2UI Guidance",
            description: "Negotiated A2UI catalog and usage guidance",
            description_key: Some("capabilities.extension.context.a2ui.description"),
            provider_pack_id: "framework.a2ui",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "capability.personai",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "PersonAiToolProvider",
            description: "Account-bound remote tools",
            description_key: Some("capabilities.extension.tools.personai.description"),
            provider_pack_id: "framework.personai",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "framework.web.tools",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "WebToolsPlugin",
            description: "Public webpage fetching",
            description_key: Some("capabilities.extension.tools.web.description"),
            provider_pack_id: "framework.local-first",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "framework.media.tools",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "MediaToolsPlugin",
            description: "Scoped image and PDF readers",
            description_key: Some("capabilities.extension.tools.media.description"),
            provider_pack_id: "framework.local-first",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "framework.remote-access.tools",
            raw_extension_point: "framework.tool-provider",
            extension_name: "Tool",
            implementation: "RemoteAccessTools",
            description: "Mobile pairing, access tokens and remote listener controls",
            description_key: Some("capabilities.extension.tools.remote_access.description"),
            provider_pack_id: eliteforge_agent_capability_official_remote_access::PACK_ID,
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "tron.tool.audit",
            raw_extension_point: "framework.tool-middleware",
            extension_name: "Observe",
            implementation: "ToolAudit middleware",
            description: "Tool audit middleware",
            description_key: Some("capabilities.extension.observe.audit.description"),
            provider_pack_id: "tron.tool.audit",
            provider: "Tron",
            provider_pack_exists: false,
        },
        BuiltinExtension {
            implementation_id: "framework.context-assembler",
            raw_extension_point: "framework.context-assembler",
            extension_name: "Context",
            implementation: "TronContext + bounded context preparation",
            description: "Bounded Tron context preparation",
            description_key: Some("capabilities.extension.context.harness.description"),
            provider_pack_id: "tron.harness",
            provider: "Tron",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "framework.external-agent",
            raw_extension_point: "framework.external-agent",
            extension_name: "External Agent",
            implementation: "HostExternalAgent",
            description: "Host adapter for external Agent execution and session bridging",
            description_key: Some("capabilities.extension.external_agent.host.description"),
            provider_pack_id: "framework.external-agent",
            provider: "Tron",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "framework.loop",
            raw_extension_point: "framework.agent-loop",
            extension_name: "Runtime",
            implementation: "Independent ExternalAgentLoop",
            description: "Independent external execution with native session ownership and observation events",
            description_key: Some("capabilities.extension.external_agent.runtime.description"),
            provider_pack_id: "framework.external-agent",
            provider: "EliteForge",
            provider_pack_exists: true,
        },
        BuiltinExtension {
            implementation_id: "framework.storage.local",
            raw_extension_point: "framework.conversation-store",
            extension_name: "Storage",
            implementation: "LocalStoragePlugin",
            description: "Local SQLite and filesystem storage",
            description_key: Some("capabilities.extension.storage.local.description"),
            provider_pack_id: "framework.storage.local",
            provider: "EliteForge",
            provider_pack_exists: false,
        },
    ]
}

fn builtin_extension_implementations(locale: &str) -> Vec<ExtensionImplementationInfo> {
    builtin_extension_rows()
        .into_iter()
        .map(|row| {
            let extension_point = normalize_extension_point(row.raw_extension_point);
            let selection_mode = extension_point_selection_mode(&extension_point);
            ExtensionImplementationInfo {
                implementation_id: row.implementation_id.into(),
                extension_point,
                raw_extension_point: row.raw_extension_point.into(),
                extension_name: row.extension_name.into(),
                implementation: row.implementation.into(),
                description: row.description_key.map_or_else(
                    || row.description.to_owned(),
                    |key| tron_i18n::translate(locale, key).into_owned(),
                ),
                provider_pack_id: row.provider_pack_id.into(),
                provider_pack_name: if row.provider_pack_exists {
                    builtin_pack_text_keys(row.provider_pack_id).map_or_else(
                        || row.provider_pack_id.to_owned(),
                        |(name_key, _)| tron_i18n::translate(locale, name_key).into_owned(),
                    )
                } else {
                    core_service_name_key(row.provider_pack_id)
                        .map(|key| tron_i18n::translate(locale, key).into_owned())
                        .unwrap_or_default()
                },
                provider: row.provider.into(),
                provider_pack_exists: row.provider_pack_exists,
                provider_pack_configurable: row.provider_pack_exists
                    && super::host::host_pack_configuration::builtin_pack_configurable(
                        row.provider_pack_id,
                    ),
                selection_mode,
                status: ExtensionImplementationStatus::Disabled,
                pack_enabled: false,
                can_toggle: false,
            }
        })
        .collect()
}

/// Host services are not backed by a capability pack, so they have no pack
/// entry to read a label from. Name the service itself instead of showing the
/// generic "system core" placeholder in the capability column.
fn core_service_name_key(id: &str) -> Option<&'static str> {
    Some(match id {
        "framework.model.connection.tron" => "capabilities.extension.model.connection.name",
        "tron.tool.audit" => "capabilities.extension.observe.audit.name",
        "framework.storage.local" => "capabilities.extension.storage.local.name",
        _ => return None,
    })
}

pub(super) fn pack_extension_implementations(locale: &str) -> Vec<ExtensionImplementationInfo> {
    builtin_extension_implementations(locale)
}

fn pack_enabled_for(
    packs: &std::collections::BTreeMap<String, bool>,
    pack_id: &str,
    provider_pack_exists: bool,
) -> bool {
    if !provider_pack_exists {
        // Core host services have no capability pack switch.
        return true;
    }
    match packs.get(pack_id) {
        Some(enabled) => *enabled,
        None => is_builtin_pack_id(pack_id),
    }
}

/// Resolve the four display states after the complete catalog is known: a
/// single-implementation required point is `Required`, while a point with
/// multiple available implementations uses the persisted exclusive selection.
fn finalize_extension_statuses(
    items: &mut [ExtensionImplementationInfo],
    implementations: &std::collections::BTreeMap<String, bool>,
    selected_implementations: &std::collections::BTreeMap<String, String>,
) {
    let mut available = std::collections::BTreeMap::<String, Vec<String>>::new();
    for item in items.iter() {
        if item.pack_enabled {
            available
                .entry(item.extension_point.clone())
                .or_default()
                .push(item.implementation_id.clone());
        }
    }
    for item in items.iter_mut() {
        if item.selection_mode == ExtensionSelectionMode::SingleRequired {
            if !item.pack_enabled {
                item.status = ExtensionImplementationStatus::PackDisabled;
                item.can_toggle = false;
                continue;
            }
            let candidates = available.get(&item.extension_point);
            let count = candidates.map_or(0, Vec::len);
            if count <= 1 {
                item.status = ExtensionImplementationStatus::Required;
                item.can_toggle = false;
                continue;
            }
            let chosen = selected_implementations
                .get(&item.extension_point)
                .filter(|id| candidates.is_some_and(|ids| ids.iter().any(|c| c == *id)))
                .cloned()
                .or_else(|| candidates.and_then(|ids| ids.first().cloned()));
            if chosen.as_deref() == Some(item.implementation_id.as_str()) {
                item.status = ExtensionImplementationStatus::Effective;
                item.can_toggle = false;
            } else {
                item.status = ExtensionImplementationStatus::Disabled;
                item.can_toggle = true;
            }
            continue;
        }
        if !item.pack_enabled {
            item.status = ExtensionImplementationStatus::PackDisabled;
            item.can_toggle = false;
            continue;
        }
        let enabled = implementations
            .get(&item.implementation_id)
            .copied()
            .unwrap_or(true);
        item.status = if enabled {
            ExtensionImplementationStatus::Effective
        } else {
            ExtensionImplementationStatus::Disabled
        };
        item.can_toggle = true;
    }
}

pub fn extension_implementation_catalog(locale: &str) -> Vec<ExtensionImplementationInfo> {
    let mut items = builtin_extension_implementations(locale);
    for item in items.iter_mut() {
        item.pack_enabled = pack_enabled_for(
            &std::collections::BTreeMap::new(),
            &item.provider_pack_id,
            item.provider_pack_exists,
        );
    }
    finalize_extension_statuses(
        &mut items,
        &std::collections::BTreeMap::new(),
        &std::collections::BTreeMap::new(),
    );
    items
}

pub fn extension_implementation_catalog_with_state(
    packs: &std::collections::BTreeMap<String, bool>,
    implementations: &std::collections::BTreeMap<String, bool>,
    selected_implementations: &std::collections::BTreeMap<String, String>,
    uninstalled_builtins: &std::collections::BTreeSet<String>,
    locale: &str,
) -> Vec<ExtensionImplementationInfo> {
    let mut items: Vec<ExtensionImplementationInfo> = builtin_extension_implementations(locale)
        .into_iter()
        .filter(|item| !uninstalled_builtins.contains(&item.provider_pack_id))
        .collect();
    for item in items.iter_mut() {
        item.pack_enabled =
            pack_enabled_for(packs, &item.provider_pack_id, item.provider_pack_exists);
    }
    finalize_extension_statuses(&mut items, implementations, selected_implementations);
    items
}

pub fn installed_extension_implementations(
    root: &std::path::Path,
    packs: &std::collections::BTreeMap<String, bool>,
    implementations: &std::collections::BTreeMap<String, bool>,
    selected_implementations: &std::collections::BTreeMap<String, String>,
    locale: &str,
) -> Result<Vec<ExtensionImplementationInfo>, String> {
    installed_extension_implementations_with_uninstalled(
        root,
        packs,
        implementations,
        selected_implementations,
        locale,
        &std::collections::BTreeSet::new(),
    )
}

pub fn installed_extension_implementations_with_uninstalled(
    root: &std::path::Path,
    packs: &std::collections::BTreeMap<String, bool>,
    implementations: &std::collections::BTreeMap<String, bool>,
    selected_implementations: &std::collections::BTreeMap<String, String>,
    locale: &str,
    uninstalled_builtins: &std::collections::BTreeSet<String>,
) -> Result<Vec<ExtensionImplementationInfo>, String> {
    let mut items: Vec<ExtensionImplementationInfo> = extension_implementation_catalog_with_state(
        packs,
        implementations,
        selected_implementations,
        uninstalled_builtins,
        locale,
    );
    for (_, _, manifest) in latest_installed_manifests(root)? {
        for implementation in manifest.implementations {
            let extension_point = normalize_extension_point(&implementation.extension);
            let selection_mode = extension_point_selection_mode(&extension_point);
            let description = implementation
                .metadata
                .get("description")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            items.push(ExtensionImplementationInfo {
                implementation_id: implementation.id.clone(),
                extension_name: extension_point_name(&extension_point).to_owned(),
                extension_point,
                raw_extension_point: implementation.extension,
                implementation: implementation.id,
                description,
                provider_pack_id: manifest.id.clone(),
                provider_pack_name: manifest.name.clone(),
                provider: tron_i18n::translate(
                    locale,
                    "agent_runtime.capability.external_provider",
                )
                .into_owned(),
                provider_pack_exists: true,
                provider_pack_configurable: !manifest.config_schema.is_null(),
                selection_mode,
                status: ExtensionImplementationStatus::Disabled,
                pack_enabled: packs.get(&manifest.id).copied().unwrap_or(false),
                can_toggle: false,
            });
        }
    }
    finalize_extension_statuses(&mut items, implementations, selected_implementations);
    Ok(items)
}
