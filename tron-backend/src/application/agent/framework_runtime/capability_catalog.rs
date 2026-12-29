use serde::Serialize;

use eliteforge_agent_external_account::OAuth2ProviderSpec;

#[path = "capability_contents.rs"]
mod contents;
use contents::{CapabilityContentInfo, builtin_contents, installed_contents};

#[path = "capability_readme.rs"]
mod readme;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityPackDependency {
    pub pack_id: String,
    /// Display name of the dependency when it is installed; the ID otherwise.
    pub name: String,
    pub required_version: String,
    /// Version currently on disk for the dependency, whatever its status.
    pub installed_version: Option<String>,
    pub status: CapabilityPackDependencyStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityPackDependencyStatus {
    /// An installed version satisfies the requirement.
    Installed,
    /// The dependency is not installed.
    Missing,
    /// Installed, but no installed version satisfies the requirement.
    Incompatible,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityPackDependent {
    /// Installed pack whose manifest declares a dependency on this pack.
    pub pack_id: String,
    pub name: String,
    /// Whether the dependent is currently active. The catalog reads manifests
    /// only, so callers that know the host state refresh this through
    /// [`CapabilityPackInfo::sync_dependent_enabled`] after fixing `effective`.
    pub enabled: bool,
}

/// OAuth2 provider contract declared by a capability pack manifest.
///
/// Only the display metadata and the declared scope catalog are exposed; OAuth
/// endpoints and any client credentials stay in the manifest / host vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityOAuth2Provider {
    pub id: String,
    pub account_kind: String,
    pub display_name: String,
    pub client_secret_required: bool,
    pub default_scopes: Vec<String>,
    pub scopes: Vec<CapabilityOAuth2Scope>,
}

/// One scope a manifest-declared OAuth2 provider may grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityOAuth2Scope {
    pub id: String,
    pub name: String,
    pub description: String,
}

impl From<&OAuth2ProviderSpec> for CapabilityOAuth2Provider {
    fn from(provider: &OAuth2ProviderSpec) -> Self {
        Self {
            id: provider.id.clone(),
            account_kind: provider.account_kind.clone(),
            display_name: provider.display_name.clone(),
            client_secret_required: provider.client_secret_required,
            default_scopes: provider.default_scopes.clone(),
            scopes: provider
                .scopes
                .iter()
                .map(|scope| CapabilityOAuth2Scope {
                    id: scope.id.clone(),
                    name: scope.name.clone(),
                    description: scope.description.clone().unwrap_or_default(),
                })
                .collect(),
        }
    }
}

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
    /// Three-tier lifecycle governing disable and uninstall rules.
    pub lifecycle: super::host::PackLifecycle,
    /// Whether this pack can be disabled at runtime.
    pub can_disable: bool,
    /// Whether this pack can be uninstalled from disk.
    pub can_uninstall: bool,
    pub kind: String,
    pub category: Option<String>,
    pub contents: Vec<CapabilityContentInfo>,
    /// Manifest dependencies of the latest installed release, resolved against
    /// the other installed packs. Empty for built-in packs, which have no
    /// on-disk manifest.
    pub dependencies: Vec<CapabilityPackDependency>,
    /// Installed packs whose manifest declares a dependency on this pack.
    pub dependents: Vec<CapabilityPackDependent>,
    /// External account kinds and scopes the package may use, read from its
    /// manifest. Empty for built-in packs, which have no on-disk manifest.
    pub external_accounts: Vec<eliteforge_agent_external_account::ExternalAccountRequirement>,
    /// OAuth2 providers and their complete display scope catalog declared by
    /// the manifest. Empty for built-in packs.
    pub oauth2_providers: Vec<CapabilityOAuth2Provider>,
    /// Enabled pack skills that currently have no enabled agent grant.
    pub unassigned_skill_count: usize,
}

impl CapabilityPackInfo {
    /// Whether the pack's manifest declares a dependency on `pack_id`.
    pub fn depends_on(&self, pack_id: &str) -> bool {
        self.dependencies.iter().any(|d| d.pack_id == pack_id)
    }

    /// Installed, active packs whose manifest declares a dependency on `pack_id`.
    pub fn enabled_dependents<'a>(
        packs: &'a [CapabilityPackInfo],
        pack_id: &str,
    ) -> Vec<&'a CapabilityPackInfo> {
        packs
            .iter()
            .filter(|pack| pack.effective && pack.id != pack_id && pack.depends_on(pack_id))
            .collect()
    }

    /// Refresh every `dependents[].enabled` from the listed pack's own
    /// `effective` value.
    ///
    /// The catalog functions only read manifests and cannot see the host's
    /// active state, so a caller that fixes `effective` afterwards (for example
    /// with `FrameworkHost::is_pack_active`) must call this before serializing.
    pub fn sync_dependent_enabled(packs: &mut [CapabilityPackInfo]) {
        let active: std::collections::BTreeMap<String, bool> = packs
            .iter()
            .map(|pack| (pack.id.clone(), pack.effective))
            .collect();
        Self::sync_dependent_enabled_with(packs, &active);
    }

    /// Resolve `dependents[].enabled` from an explicit active map. A caller that
    /// filtered the records (for example by pack id) must build the map from
    /// the whole installed set, because a dependent is then absent from the
    /// response and must not be reported as disabled.
    pub fn sync_dependent_enabled_with(
        packs: &mut [CapabilityPackInfo],
        active: &std::collections::BTreeMap<String, bool>,
    ) {
        for pack in packs.iter_mut() {
            for dependent in &mut pack.dependents {
                dependent.enabled = active.get(&dependent.pack_id).copied().unwrap_or(false);
            }
        }
    }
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

/// Dependency declarations of every installed manifest, joined into
/// per-pack dependency statuses and reverse edges. Built-in packs have no
/// on-disk manifest, so they only ever appear as dependents.
#[derive(Debug, Default)]
struct InstalledPackGraph {
    dependencies: std::collections::BTreeMap<String, Vec<CapabilityPackDependency>>,
    dependents: std::collections::BTreeMap<String, Vec<CapabilityPackDependent>>,
}

impl InstalledPackGraph {
    fn read(root: &std::path::Path) -> Result<Self, String> {
        Ok(Self::from_manifests(&latest_installed_manifests(root)?))
    }

    fn from_manifests(manifests: &[InstalledManifest]) -> Self {
        let installed: std::collections::BTreeMap<
            &str,
            (
                &semver::Version,
                &eliteforge_agent_capability_runtime::CapabilityPackManifest,
            ),
        > = manifests
            .iter()
            .map(|(version, _, manifest)| (manifest.id.as_str(), (version, manifest)))
            .collect();
        let mut graph = Self::default();
        for (_, _, manifest) in manifests {
            let dependencies = manifest
                .dependencies
                .iter()
                .map(|dependency| {
                    let found = installed.get(dependency.id.as_str());
                    let (installed_version, status) = match found {
                        Some((version, _)) if dependency.version.matches(version) => (
                            Some(version.to_string()),
                            CapabilityPackDependencyStatus::Installed,
                        ),
                        Some((version, _)) => (
                            Some(version.to_string()),
                            CapabilityPackDependencyStatus::Incompatible,
                        ),
                        None => (None, CapabilityPackDependencyStatus::Missing),
                    };
                    CapabilityPackDependency {
                        pack_id: dependency.id.clone(),
                        name: found
                            .map(|(_, depender_manifest)| depender_manifest.name.clone())
                            .unwrap_or_else(|| dependency.id.clone()),
                        required_version: dependency.version.to_string(),
                        installed_version,
                        status,
                    }
                })
                .collect();
            graph.dependencies.insert(manifest.id.clone(), dependencies);
            for dependency in &manifest.dependencies {
                graph
                    .dependents
                    .entry(dependency.id.clone())
                    .or_default()
                    .push(CapabilityPackDependent {
                        pack_id: manifest.id.clone(),
                        name: manifest.name.clone(),
                        enabled: false,
                    });
            }
        }
        graph
    }

    fn dependencies_of(&self, id: &str) -> Vec<CapabilityPackDependency> {
        self.dependencies.get(id).cloned().unwrap_or_default()
    }

    fn dependents_of(&self, id: &str) -> Vec<CapabilityPackDependent> {
        self.dependents.get(id).cloned().unwrap_or_default()
    }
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

pub fn read_installed_pack_readme(
    root: &std::path::Path,
    pack_id: &str,
    file_name: &str,
) -> Result<Option<String>, String> {
    let manifests = latest_installed_manifests(root)?;
    let Some((_, path, _)) = manifests
        .into_iter()
        .find(|(_, _, manifest)| manifest.id == pack_id)
    else {
        return Ok(None);
    };
    readme::installed_readme_file(&path, file_name)
}

pub fn query_installed_capability_packs(
    root: &std::path::Path,
    locale: &str,
    include_contents: bool,
    id: Option<&str>,
) -> Result<Vec<CapabilityPackInfo>, String> {
    let mut packs: Vec<CapabilityPackInfo> = capability_pack_entries(include_contents, id, locale);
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
                item.display_name = name;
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
    let manifests = latest_installed_manifests(root)?;
    let graph = InstalledPackGraph::from_manifests(&manifests);
    for (_, path, manifest) in manifests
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
            id: manifest.id.clone(),
            name: manifest.name.clone(),
            version: manifest.version.to_string(),
            description: installed_description(&manifest, &path, locale),
            provider: tron_i18n::translate(locale, "agent_runtime.capability.external_provider")
                .into_owned(),
            updated_at: None,
            effective: false,
            builtin: false,
            lifecycle: super::host::PackLifecycle::External,
            can_disable: true,
            can_uninstall: true,
            kind: "capability".into(),
            category: manifest.category.clone(),
            dependencies: graph.dependencies_of(&manifest.id),
            dependents: graph.dependents_of(&manifest.id),
            external_accounts: manifest.external_accounts.clone(),
            oauth2_providers: manifest
                .oauth2_providers
                .iter()
                .map(CapabilityOAuth2Provider::from)
                .collect(),
            unassigned_skill_count: 0,
        });
    }
    // Built-in packs carry no manifest dependencies but can still be depended on
    // by imported packs.
    for pack in packs.iter_mut().filter(|pack| pack.builtin) {
        pack.dependents = graph.dependents_of(&pack.id);
    }
    CapabilityPackInfo::sync_dependent_enabled(&mut packs);
    Ok(packs)
}

/// Stable resource keys for a built-in capability pack label.
fn builtin_pack_text_keys(id: &str) -> Option<(&'static str, &'static str)> {
    let meta = super::host::host_pack_registry::host_pack_registry()
        .get(id)?
        .meta();
    Some((meta.name_key, meta.description_key))
}

pub fn builtin_pack_categories() -> Vec<String> {
    super::host::host_pack_registry::host_pack_registry().categories()
}

/// Whether a capability pack id belongs to the compiled-in host pack registry
/// (system or built-in). This is the same predicate as
/// `FrameworkHost::builtin_pack`, exposed for layers that must distinguish
/// built-in default skills from externally installed packs.
pub fn is_builtin_capability_pack(id: &str) -> bool {
    super::host::host_pack_registry::host_pack_registry().contains(id)
}

/// Card description of an installed pack: the provider's localized
/// `manifest.description` first, then the README's first paragraph, and the
/// generic imported-package text only when a pack documents itself nowhere.
fn installed_description(
    manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest,
    path: &std::path::Path,
    locale: &str,
) -> String {
    if let Some(text) = localized_manifest_text(&manifest.description, locale) {
        return text;
    }
    if let Some(text) = readme::installed_summary(path, locale) {
        return text;
    }
    tron_i18n::translate(
        locale,
        "agent_runtime.capability.imported_package_description",
    )
    .into_owned()
}

/// Pick the entry closest to the requested locale: exact tag, then the bare
/// language, then English, then whichever entry the provider wrote first.
pub(super) fn localized_manifest_text(
    texts: &std::collections::BTreeMap<String, String>,
    locale: &str,
) -> Option<String> {
    if texts.is_empty() {
        return None;
    }
    let locale = locale.trim().to_ascii_lowercase();
    let language = locale.split('-').next().unwrap_or_default().to_owned();
    let find = |matches: &dyn Fn(&str) -> bool| {
        texts
            .iter()
            .find(|(tag, _)| matches(&tag.trim().to_ascii_lowercase()))
            .map(|(_, text)| text.clone())
    };
    find(&|tag| tag == locale)
        .or_else(|| find(&|tag| tag == language))
        .or_else(|| find(&|tag| tag == "en" || tag.starts_with("en-")))
        .or_else(|| texts.values().next().cloned())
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
    let graph = InstalledPackGraph::read(root)?;
    Ok(CapabilityPackInfo {
        last_error: None,
        configurable: !installed.manifest.config_schema.is_null(),
        cua_driver_sdk_version: installed_upstream_sdk_version(
            &installed.path,
            &installed.manifest,
        )?,
        readme: None,
        contents,
        id: installed.manifest.id.clone(),
        name: installed.manifest.name.clone(),
        version: installed.manifest.version.to_string(),
        description: installed_description(&installed.manifest, &installed.path, locale),
        provider: tron_i18n::translate(locale, "agent_runtime.capability.external_provider")
            .into_owned(),
        updated_at: None,
        effective: false,
        builtin: false,
        lifecycle: super::host::PackLifecycle::External,
        can_disable: true,
        can_uninstall: true,
        kind: "capability".into(),
        category: installed.manifest.category.clone(),
        dependencies: graph.dependencies_of(&installed.manifest.id),
        dependents: graph.dependents_of(&installed.manifest.id),
        external_accounts: installed.manifest.external_accounts.clone(),
        oauth2_providers: installed
            .manifest
            .oauth2_providers
            .iter()
            .map(CapabilityOAuth2Provider::from)
            .collect(),
        unassigned_skill_count: 0,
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
    super::host::host_pack_registry::host_pack_registry()
        .all()
        .iter()
        .filter(|pack| id.is_none_or(|target| pack.meta().id == target))
        .map(|pack| {
            let meta = pack.meta();
            CapabilityPackInfo {
                last_error: None,
                configurable: super::host::host_pack_configuration::builtin_pack_configurable(
                    meta.id,
                ),
                contents: if include_contents {
                    builtin_contents(meta.id, locale)
                } else {
                    vec![]
                },
                id: meta.id.into(),
                name: meta.name.into(),
                version: meta.version.into(),
                cua_driver_sdk_version: None,
                description: meta.description.into(),
                readme: if include_contents {
                    pack.readme(locale)
                } else {
                    None
                },
                provider: meta.provider.into(),
                updated_at: meta.updated_at.map(str::to_owned),
                effective: true,
                builtin: meta.lifecycle.is_builtin(),
                lifecycle: meta.lifecycle,
                can_disable: meta.lifecycle.can_disable(),
                can_uninstall: meta.lifecycle.can_uninstall(),
                kind: "capability".into(),
                category: Some(meta.category.to_owned()),
                dependencies: vec![],
                dependents: vec![],
                external_accounts: vec![],
                oauth2_providers: vec![],
                unassigned_skill_count: 0,
            }
        })
        .collect()
}

pub fn capability_pack_catalog_with_state(
    enabled: &std::collections::BTreeMap<String, bool>,
) -> Vec<CapabilityPackInfo> {
    let mut packs = capability_pack_catalog();
    for pack in packs.iter_mut() {
        pack.effective = if pack.lifecycle == super::host::PackLifecycle::System {
            true
        } else {
            enabled.get(&pack.id).copied().unwrap_or(true)
        };
    }
    CapabilityPackInfo::sync_dependent_enabled(&mut packs);
    packs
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
        "framework.media-hydrator" => "media-hydrator",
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
        "media-hydrator" => "Media Hydrator",
        "oauth2-engine" => "OAuth",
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

fn host_core_extension_rows() -> Vec<BuiltinExtension> {
    vec![BuiltinExtension {
        implementation_id: "framework.model.connection.tron",
        raw_extension_point: "framework.chat-model",
        extension_name: "Model",
        implementation: "TronChatModel",
        description: "Tron chat model connection",
        description_key: Some("capabilities.extension.model.connection.description"),
        provider_pack_id: "framework.model.connection.tron",
        provider: "Tron",
        provider_pack_exists: false,
    }]
}

fn builtin_extension_rows() -> Vec<BuiltinExtension> {
    let mut rows = host_core_extension_rows();
    for pack in super::host::host_pack_registry::host_pack_registry().all() {
        let pack_id = pack.meta().id;
        for ext in pack.extensions() {
            rows.push(BuiltinExtension {
                implementation_id: ext.implementation_id,
                raw_extension_point: ext.raw_extension_point,
                extension_name: ext.extension_name,
                implementation: ext.implementation,
                description: ext.description,
                description_key: ext.description_key,
                provider_pack_id: pack_id,
                provider: ext.provider,
                provider_pack_exists: true,
            });
        }
    }
    rows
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
    let lifecycle = super::host::host_pack_registry::pack_lifecycle(pack_id);
    if lifecycle == super::host::PackLifecycle::System {
        return true;
    }
    match packs.get(pack_id) {
        Some(enabled) => *enabled,
        None => lifecycle.is_builtin(),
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
        if super::host::host_pack_registry::host_pack_registry()
            .is_required_extension(&item.implementation_id)
        {
            item.status = ExtensionImplementationStatus::Required;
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
    locale: &str,
) -> Vec<ExtensionImplementationInfo> {
    let mut items: Vec<ExtensionImplementationInfo> = builtin_extension_implementations(locale);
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
    let mut items: Vec<ExtensionImplementationInfo> = extension_implementation_catalog_with_state(
        packs,
        implementations,
        selected_implementations,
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
