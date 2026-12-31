//! Join the GitHub registry catalog to this profile's installed runtime, before paging local filters.
use crate::application::{
    agent::{CapabilityPackInfo, FrameworkHost, query_installed_capability_packs},
    capability::{
        error::CapabilityCenterError,
        github_registry::{
            GitHubCapabilityRegistry, PlatformScope, PlatformTarget, RegistryIndex,
            RegistryPack, RegistryRelease, ResolvedReleaseDetail, current_host_platform,
            derive_platform_metadata, derive_tier_labels, is_compatible_with_host,
            resolve_localized_text, runtime_kind_label,
        },
    },
};
use eliteforge_agent_capability_runtime::CapabilityPackManifest;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CenterStatus {
    #[default]
    All,
    Installed,
    PendingConfig,
    Updatable,
    Enabled,
    Disabled,
}

pub struct CenterQuery {
    pub current: u64,
    pub size: u64,
    pub keyword: Option<String>,
    pub category: Option<String>,
    pub source: Option<String>,
    pub status: CenterStatus,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CenterPack {
    pub pack_id: String,
    pub release_id: Option<String>,
    pub name: String,
    pub description: String,
    pub author: String,
    pub version: String,
    pub source: String,
    pub category: Option<String>,
    pub categories: Vec<String>,
    pub installed_version: Option<String>,
    pub enabled: bool,
    /// Enabled pack skills that currently have no enabled agent grant.
    pub unassigned_skill_count: usize,
    pub last_error: Option<String>,
    pub builtin: bool,
    pub lifecycle: crate::application::agent::PackLifecycle,
    pub can_disable: bool,
    pub can_uninstall: bool,
    pub update_available: bool,
    pub update_check_failed: bool,
    pub file_size: Option<u64>,
    pub downloads: Option<u64>,
    pub stars: Option<u64>,
    pub repo_url: Option<String>,
    /// Three-tier platform (`any` or `<os>-<arch>`), when declared.
    pub platform: Option<String>,
    /// Three-tier runtime (`declarative` | `wasm` | `native`), when declared.
    pub runtime: Option<String>,
    pub platform_scope: PlatformScope,
    pub platforms: Vec<PlatformTarget>,
    pub compatible_with_current_platform: bool,
}

impl CenterPack {
    pub fn from_registry_pack(
        pack: &RegistryPack,
        local: Option<&CapabilityPackInfo>,
        last_error: Option<String>,
        locale: &str,
    ) -> Self {
        let latest = &pack.releases[0];
        let update_available =
            local.is_some_and(|p| !p.builtin && newer(&latest.version, &p.version));
        let compatible = is_compatible_with_host(
            latest.platform_scope,
            &latest.platforms,
            latest.parsed_manifest.as_ref(),
        );
        let (derived_platform, derived_runtime) = latest
            .parsed_manifest
            .as_ref()
            .map(|manifest| {
                derive_tier_labels(manifest, latest.platform_scope, &latest.platforms)
            })
            .unwrap_or((None, None));
        Self {
            pack_id: pack.pack_id.clone(),
            release_id: Some(latest.release_id.clone()),
            name: pack.name.clone(),
            description: resolve_localized_text(&pack.description, locale),
            author: pack.author.clone(),
            version: latest.version.clone(),
            source: pack.source.clone(),
            category: pack.category.clone(),
            categories: pack.categories.clone(),
            installed_version: local.map(|p| p.version.clone()),
            enabled: local.is_some_and(|p| p.effective),
            unassigned_skill_count: local.map_or(0, |p| p.unassigned_skill_count),
            last_error: last_error.or_else(|| local.and_then(|p| p.last_error.clone())),
            builtin: local.is_some_and(|p| p.builtin),
            lifecycle: local
                .map(|p| p.lifecycle)
                .unwrap_or(crate::application::agent::PackLifecycle::External),
            can_disable: local.map(|p| p.can_disable).unwrap_or(true),
            can_uninstall: local.map(|p| p.can_uninstall).unwrap_or(true),
            update_available,
            update_check_failed: false,
            file_size: Some(latest.file_size),
            downloads: latest.downloads,
            stars: pack.stars,
            repo_url: Some(pack.repo_url.clone()),
            platform: pack.platform.clone().or(derived_platform),
            runtime: pack.runtime.clone().or(derived_runtime),
            platform_scope: latest.platform_scope,
            platforms: latest.platforms.clone(),
            compatible_with_current_platform: compatible,
        }
    }

    pub fn from_resolved_detail(
        detail: &ResolvedReleaseDetail,
        local: Option<&CapabilityPackInfo>,
        locale: &str,
    ) -> Self {
        let update_available =
            local.is_some_and(|p| !p.builtin && newer(&detail.version, &p.version));
        let (platform, runtime) =
            derive_tier_labels(&detail.manifest, detail.platform_scope, &detail.platforms);
        Self {
            pack_id: detail.pack_id.clone(),
            release_id: Some(detail.release_id.clone()),
            name: detail.name.clone(),
            description: resolve_localized_text(&detail.description, locale),
            author: detail.author.clone(),
            version: detail.version.clone(),
            source: detail.source.clone(),
            category: detail.category.clone(),
            categories: detail.categories.clone(),
            installed_version: local.map(|p| p.version.clone()),
            enabled: local.is_some_and(|p| p.effective),
            unassigned_skill_count: local.map_or(0, |p| p.unassigned_skill_count),
            last_error: local.and_then(|p| p.last_error.clone()),
            builtin: local.is_some_and(|p| p.builtin),
            lifecycle: local
                .map(|p| p.lifecycle)
                .unwrap_or(crate::application::agent::PackLifecycle::External),
            can_disable: local.map(|p| p.can_disable).unwrap_or(true),
            can_uninstall: local.map(|p| p.can_uninstall).unwrap_or(true),
            update_available,
            update_check_failed: false,
            file_size: Some(detail.file_size),
            downloads: detail.downloads,
            stars: detail.stars,
            repo_url: Some(detail.repo_url.clone()),
            platform,
            runtime,
            platform_scope: detail.platform_scope,
            platforms: detail.platforms.clone(),
            compatible_with_current_platform: detail.compatible_with_current_platform,
        }
    }

    fn local(
        pack: CapabilityPackInfo,
        failed: bool,
        platform_scope: PlatformScope,
        platforms: Vec<PlatformTarget>,
        compatible: bool,
        platform: Option<String>,
        runtime: Option<String>,
    ) -> Self {
        let builtin = pack.builtin;
        Self {
            pack_id: pack.id,
            release_id: None,
            name: pack.name,
            description: pack.description,
            author: pack.provider,
            version: pack.version.clone(),
            source: if builtin { "official" } else { "local" }.into(),
            category: pack.category.clone(),
            categories: pack.category.into_iter().collect(),
            installed_version: Some(pack.version),
            enabled: pack.effective,
            unassigned_skill_count: pack.unassigned_skill_count,
            last_error: pack.last_error,
            builtin,
            lifecycle: pack.lifecycle,
            can_disable: pack.can_disable,
            can_uninstall: pack.can_uninstall,
            update_available: false,
            update_check_failed: failed,
            file_size: None,
            downloads: None,
            stars: None,
            repo_url: None,
            platform,
            runtime,
            platform_scope,
            platforms,
            compatible_with_current_platform: compatible,
        }
    }
}

pub fn newer(remote: &str, local: &str) -> bool {
    match (
        semver::Version::parse(remote),
        semver::Version::parse(local),
    ) {
        (Ok(remote), Ok(local)) => remote.cmp_precedence(&local).is_gt(),
        _ => false,
    }
}

pub async fn installed(
    host: &FrameworkHost,
    locale: &str,
) -> Result<Vec<CapabilityPackInfo>, CapabilityCenterError> {
    let root = host.pack_root().to_path_buf();
    let locale = locale.to_owned();
    let errors = host.pack_errors();
    let mut records = tokio::task::spawn_blocking(move || {
        query_installed_capability_packs(&root, &locale, false, None)
    })
    .await
    .map_err(|_| CapabilityCenterError::StorageFailed)?
    .map_err(|_| CapabilityCenterError::StorageFailed)?;
    records.retain(|p| p.kind == "capability");
    let unassigned = match host.unassigned_pack_skills() {
        Ok(groups) => groups,
        Err(error) => {
            tracing::warn!(%error, "failed to aggregate unassigned pack skills");
            BTreeMap::new()
        }
    };
    for pack in &mut records {
        pack.effective = host.is_pack_active(&pack.id);
        pack.last_error = errors.get(&pack.id).cloned();
        pack.unassigned_skill_count = if pack.effective {
            unassigned.get(&pack.id).map_or(0, Vec::len)
        } else {
            0
        };
    }
    // `dependents[].enabled` is derived from the effective state fixed above.
    CapabilityPackInfo::sync_dependent_enabled(&mut records);
    Ok(records)
}

/// Enabled installed packs whose manifest still depends on `pack_id`, as
/// `(pack_id, name)`. A non-empty list means an uninstall or disable would
/// break them.
pub async fn enabled_dependents_of(
    host: &FrameworkHost,
    locale: &str,
    pack_id: &str,
) -> Result<Vec<(String, String)>, CapabilityCenterError> {
    let local = installed(host, locale).await?;
    Ok(CapabilityPackInfo::enabled_dependents(&local, pack_id)
        .into_iter()
        .map(|pack| (pack.id.clone(), pack.name.clone()))
        .collect())
}

async fn local_pack_platform(
    host: &FrameworkHost,
    pack: &CapabilityPackInfo,
) -> (
    PlatformScope,
    Vec<PlatformTarget>,
    bool,
    Option<String>,
    Option<String>,
) {
    if pack.builtin {
        return (PlatformScope::Universal, vec![], true, None, None);
    }
    let versions_dir = host.pack_root().join("packs").join(&pack.id).join("versions");
    let manifest_path = versions_dir.join(&pack.version).join("manifest.json");
    let pack_id = pack.id.clone();
    tokio::task::spawn_blocking(move || {
        if let Ok(bytes) = std::fs::read(manifest_path)
            && let Ok(manifest) = serde_json::from_slice::<
                eliteforge_agent_capability_runtime::CapabilityPackManifest,
            >(&bytes)
            && let Ok((scope, platforms)) =
                derive_platform_metadata(&pack_id, None, None, &manifest)
        {
            let compatible = is_compatible_with_host(scope, &platforms, Some(&manifest));
            return (
                scope,
                platforms,
                compatible,
                manifest.platform.clone(),
                manifest.runtime.map(runtime_kind_label).map(str::to_owned),
            );
        }
        (PlatformScope::Universal, vec![], true, None, None)
    })
    .await
    .unwrap_or((PlatformScope::Universal, vec![], true, None, None))
}

pub async fn page(
    registry: &GitHubCapabilityRegistry,
    host: &FrameworkHost,
    locale: &str,
    query: CenterQuery,
) -> Result<(Vec<CenterPack>, u64, bool), CapabilityCenterError> {
    if !(1..=1_000_000).contains(&query.current)
        || !(1..=100).contains(&query.size)
        || query
            .source
            .as_ref()
            .is_some_and(|s| !matches!(s.as_str(), "official" | "third_party" | "local"))
    {
        return Err(CapabilityCenterError::InvalidRequest(
            tron_i18n::Message::new("capabilities.center.invalid_request"),
        ));
    }

    let local = installed(host, locale).await?;
    let errors = host.pack_errors();
    let index_result = registry.get_index(false).await;
    let (remote_index, mut incomplete) = match index_result {
        Ok(outcome) => (Some(outcome.index), outcome.stale),
        Err(error) => {
            if query.status == CenterStatus::All || query.status == CenterStatus::Updatable {
                return Err(error);
            }
            (None, true)
        }
    };

    let mut records = Vec::new();
    match query.status {
        CenterStatus::All => {
            let remote = remote_index
                .as_deref()
                .map(|index| index.packs.as_slice())
                .unwrap_or(&[]);
            for pack in remote {
                let local_pack = local.iter().find(|p| p.id == pack.pack_id);
                let record = CenterPack::from_registry_pack(
                    pack,
                    local_pack,
                    errors.get(&pack.pack_id).cloned(),
                    locale,
                );
                // The store only lists packs that can run on this host (or are
                // universal); platform-specific packs for other hosts stay hidden.
                if record.compatible_with_current_platform {
                    records.push(record);
                }
            }
        }
        CenterStatus::Installed
        | CenterStatus::PendingConfig
        | CenterStatus::Updatable
        | CenterStatus::Enabled
        | CenterStatus::Disabled => {
            let remote = remote_index
                .as_deref()
                .map(|index| index.packs.as_slice())
                .unwrap_or(&[]);
            for pack in local {
                if (query.status == CenterStatus::Enabled && !pack.effective)
                    || (query.status == CenterStatus::Disabled && pack.effective)
                {
                    continue;
                }
                if pack.builtin {
                    records.push(CenterPack::local(
                        pack,
                        false,
                        PlatformScope::Universal,
                        vec![],
                        true,
                        None,
                        None,
                    ));
                    continue;
                }
                if let Some(remote_pack) = remote.iter().find(|r| r.pack_id == pack.id) {
                    records.push(CenterPack::from_registry_pack(
                        remote_pack,
                        Some(&pack),
                        errors.get(&pack.id).cloned(),
                        locale,
                    ));
                } else {
                    let (scope, platforms, compatible, platform, runtime) =
                        local_pack_platform(host, &pack).await;
                    records.push(CenterPack::local(
                        pack,
                        incomplete,
                        scope,
                        platforms,
                        compatible,
                        platform,
                        runtime,
                    ));
                }
            }
            if query.status != CenterStatus::Updatable {
                incomplete &= records.iter().any(|r| r.update_check_failed);
            }
            if query.status == CenterStatus::Updatable {
                records.retain(|r| r.compatible_with_current_platform);
            }
        }
    }

    let keyword = query.keyword.unwrap_or_default().trim().to_lowercase();
    records.retain(|r| {
        (query.status != CenterStatus::PendingConfig || r.unassigned_skill_count > 0)
            && (query.status != CenterStatus::Updatable || r.update_available)
            && query.source.as_ref().is_none_or(|s| &r.source == s)
            && query
                .category
                .as_ref()
                .is_none_or(|c| {
                    r.categories.iter().any(|item| item == c) || r.category.as_ref() == Some(c)
                })
            && (keyword.is_empty()
                || format!("{} {} {} {}", r.pack_id, r.name, r.description, r.author)
                    .to_lowercase()
                    .contains(&keyword))
    });

    records.sort_by(|a, b| {
        b.update_available
            .cmp(&a.update_available)
            .then_with(|| {
                b.compatible_with_current_platform
                    .cmp(&a.compatible_with_current_platform)
            })
            .then_with(|| b.stars.unwrap_or(0).cmp(&a.stars.unwrap_or(0)))
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.pack_id.cmp(&b.pack_id))
    });

    let total = records.len() as u64;
    let paged = records
        .into_iter()
        .skip(((query.current - 1) * query.size) as usize)
        .take(query.size as usize)
        .collect();
    Ok((paged, total, incomplete))
}

pub async fn categories(
    registry: &GitHubCapabilityRegistry,
) -> Result<Vec<String>, CapabilityCenterError> {
    let mut categories = Vec::new();
    if let Ok(outcome) = registry.get_index(false).await {
        for category in &outcome.index.categories {
            if !categories.contains(category) {
                categories.push(category.clone());
            }
        }
        for pack in &outcome.index.packs {
            for category in &pack.categories {
                if !categories.contains(category) {
                    categories.push(category.clone());
                }
            }
            if let Some(category) = &pack.category
                && !categories.contains(category)
            {
                categories.push(category.clone());
            }
        }
    }
    for builtin in crate::application::agent::framework_runtime::builtin_pack_categories() {
        if !categories.contains(&builtin) {
            categories.push(builtin);
        }
    }
    Ok(categories)
}

pub async fn versions(
    registry: &GitHubCapabilityRegistry,
    pack_id: &str,
    current: u64,
    size: u64,
) -> Result<(Vec<(String, String)>, u64), CapabilityCenterError> {
    if !(1..=1_000_000).contains(&current) || !(1..=100).contains(&size) {
        return Err(CapabilityCenterError::InvalidRequest(
            tron_i18n::Message::new("capabilities.center.invalid_request"),
        ));
    }
    let outcome = registry.get_index(false).await?;
    let Some(pack) = outcome.index.packs.iter().find(|p| p.pack_id == pack_id) else {
        return Ok((vec![], 0));
    };
    let total = pack.releases.len() as u64;
    let records = pack
        .releases
        .iter()
        .skip(((current - 1) * size) as usize)
        .take(size as usize)
        .map(|r| (r.release_id.clone(), r.version.clone()))
        .collect();
    Ok((records, total))
}

pub enum InstallBlock {
    Manifest(String),
    Identity,
    Dependency(String),
    Platform(String),
    Builtin,
    NotNewer,
}

pub fn install_block_message(block: InstallBlock, locale: &str) -> String {
    match block {
        InstallBlock::Manifest(detail) => format!(
            "{}: {detail}",
            tron_i18n::t!("capabilities.center.manifest_incompatible", locale = locale)
        ),
        InstallBlock::Identity => {
            tron_i18n::t!("capabilities.center.release_mismatch", locale = locale).into_owned()
        }
        InstallBlock::Dependency(value) => format!(
            "{}: {value}",
            tron_i18n::t!("capabilities.center.dependency_required", locale = locale)
        ),
        InstallBlock::Platform(value) => format!(
            "{}: {value}",
            tron_i18n::t!("capabilities.center.platform_unsupported", locale = locale)
        ),
        InstallBlock::Builtin => {
            tron_i18n::t!("capabilities.center.builtin", locale = locale).into_owned()
        }
        InstallBlock::NotNewer => {
            tron_i18n::t!("capabilities.center.not_newer", locale = locale).into_owned()
        }
    }
}

/// Validate the release itself and make sure every dependency it declares can
/// be satisfied, locally or through [`resolve_install_plan`].
pub async fn validate_release(
    detail: &ResolvedReleaseDetail,
    registry: &GitHubCapabilityRegistry,
    local: &[CapabilityPackInfo],
) -> Result<(), InstallBlock> {
    let plan = resolve_install_plan(detail, registry, local).await?;
    validate_release_with_plan(detail, local, &plan)
}

/// [`validate_release`] for a plan the caller already resolved.
pub fn validate_release_with_plan(
    detail: &ResolvedReleaseDetail,
    local: &[CapabilityPackInfo],
    plan: &InstallPlan,
) -> Result<(), InstallBlock> {
    if let Some(missing) = plan
        .dependencies
        .iter()
        .find(|dependency| dependency.status == ResolvedDependencyStatus::Missing)
    {
        return Err(InstallBlock::Dependency(format!(
            "{} {}",
            missing.pack_id, missing.required_version
        )));
    }
    validate_release_itself(detail, local)
}

/// Release-level checks that do not depend on the market: manifest, identity,
/// host platform and the installed version.
fn validate_release_itself(
    detail: &ResolvedReleaseDetail,
    local: &[CapabilityPackInfo],
) -> Result<(), InstallBlock> {
    let manifest = &detail.manifest;
    manifest
        .validate()
        .map_err(|e| InstallBlock::Manifest(e.to_string()))?;
    if manifest.id != detail.pack_id || manifest.version.to_string() != detail.version {
        return Err(InstallBlock::Identity);
    }
    if !is_compatible_with_host(detail.platform_scope, &detail.platforms, Some(manifest)) {
        let host = current_host_platform();
        return Err(InstallBlock::Platform(format!(
            "{} ({})",
            host.platform_key, host.os
        )));
    }
    if let Some(pack) = local.iter().find(|p| p.id == manifest.id) {
        if pack.builtin {
            return Err(InstallBlock::Builtin);
        }
        if !newer(&detail.version, &pack.version) {
            return Err(InstallBlock::NotNewer);
        }
    }
    Ok(())
}

/// Passes the dependency planner runs before settling on the last one. Real
/// graphs stabilize in two or three; the bound only guards against
/// pathological ones.
const MAX_DEPENDENCY_PASSES: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallPlanAction {
    Install,
    Upgrade,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlanStep {
    pub pack_id: String,
    pub pack_name: String,
    /// Version requirement from the depending manifest. The target step
    /// carries its own release version.
    pub required_version: String,
    pub resolved_version: String,
    pub resolved_release_id: String,
    pub action: InstallPlanAction,
    /// Archive digest the step must be installed with.
    pub expected_sha256: Option<String>,
    /// Direct manifest dependencies of this step's resolved release.
    #[serde(skip)]
    pub dependencies: Vec<(String, semver::VersionReq)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedDependencyStatus {
    /// An installed version already satisfies the requirement.
    Installed,
    /// The plan installs the dependency before the target.
    WillInstall,
    /// The plan upgrades the installed dependency before the target.
    UpgradeRequired,
    /// Neither the installed packs nor the market can satisfy the requirement.
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedDependencyView {
    pub pack_id: String,
    pub name: String,
    /// Packs whose manifest requires this dependency.
    pub required_by: Vec<String>,
    pub required_version: String,
    pub resolved_version: Option<String>,
    pub resolved_release_id: Option<String>,
    pub status: ResolvedDependencyStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPlan {
    /// Topological order: dependencies first, the target last.
    pub steps: Vec<InstallPlanStep>,
    /// Every dependency the target reaches, direct ones first.
    pub dependencies: Vec<ResolvedDependencyView>,
}

/// One install the queue runs as part of a dependency-aware batch.
#[derive(Clone, Debug)]
pub struct CapabilityInstallRequest<'a> {
    pub pack_id: &'a str,
    pub pack_name: &'a str,
    pub release_id: &'a str,
    /// Installed version the queue re-checks before importing; `None` for a
    /// fresh install.
    pub expected_installed_version: Option<String>,
    pub expected_sha256: &'a str,
    /// Direct predecessor `pack_id`s within the same batch.
    pub depends_on: Vec<&'a str>,
}

impl InstallPlan {
    /// Queue requests for every step in submission order. Each step pins the
    /// version currently on disk for its optimistic installed-version check.
    pub fn install_requests<'a>(
        &'a self,
        local: &'a [CapabilityPackInfo],
    ) -> Vec<CapabilityInstallRequest<'a>> {
        let in_batch: BTreeSet<&str> = self.steps.iter().map(|s| s.pack_id.as_str()).collect();
        self.steps
            .iter()
            .map(|step| {
                let depends_on = step
                    .dependencies
                    .iter()
                    .map(|(dep_id, _)| dep_id.as_str())
                    .filter(|dep_id| *dep_id != step.pack_id.as_str() && in_batch.contains(dep_id))
                    .collect();
                install_request_for_step(step, local, depends_on)
            })
            .collect()
    }
}

/// One dependency-aware install batch merged from several release plans.
#[derive(Clone, Debug, Default)]
pub struct InstallPlanBatch {
    pub steps: Vec<InstallPlanStep>,
    /// Per-step direct predecessor `pack_id`s that are also present in `steps`.
    pub depends_on: Vec<Vec<String>>,
}

impl InstallPlanBatch {
    /// Queue requests in merged topological order. Each step pins the version
    /// currently on disk for its optimistic installed-version check.
    pub fn install_requests<'a>(
        &'a self,
        local: &'a [CapabilityPackInfo],
    ) -> Vec<CapabilityInstallRequest<'a>> {
        self.steps
            .iter()
            .enumerate()
            .map(|(index, step)| {
                let depends_on = self
                    .depends_on
                    .get(index)
                    .map(|deps| deps.iter().map(String::as_str).collect())
                    .unwrap_or_default();
                install_request_for_step(step, local, depends_on)
            })
            .collect()
    }
}

fn install_request_for_step<'a>(
    step: &'a InstallPlanStep,
    local: &'a [CapabilityPackInfo],
    depends_on: Vec<&'a str>,
) -> CapabilityInstallRequest<'a> {
    CapabilityInstallRequest {
        pack_id: step.pack_id.as_str(),
        pack_name: step.pack_name.as_str(),
        release_id: step.resolved_release_id.as_str(),
        expected_installed_version: local
            .iter()
            .find(|p| p.id == step.pack_id)
            .map(|p| p.version.clone()),
        expected_sha256: step.expected_sha256.as_deref().unwrap_or_default(),
        depends_on,
    }
}

/// Merge per-release plans into one dependency-first order using each step's
/// real manifest dependencies.
///
/// Packages without any dependencies sort ahead of packages with dependencies,
/// and every package sorts after all of its in-batch dependencies. A package
/// reached from several plans must resolve to the same release; post-batch
/// dependency compatibility is verified against the final version view.
pub fn merge_install_plans(
    plans: &[InstallPlan],
    local: &[CapabilityPackInfo],
) -> Result<InstallPlanBatch, InstallBlock> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;

    let mut steps: BTreeMap<String, InstallPlanStep> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for plan in plans {
        for step in &plan.steps {
            match steps.get(&step.pack_id) {
                Some(existing) => {
                    let sha_matches = match (
                        existing.expected_sha256.as_deref(),
                        step.expected_sha256.as_deref(),
                    ) {
                        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                        (None, None) => true,
                        _ => false,
                    };
                    if existing.resolved_version != step.resolved_version || !sha_matches {
                        return Err(InstallBlock::Dependency(format!(
                            "conflicting releases for {}",
                            step.pack_id
                        )));
                    }
                }
                None => {
                    steps.insert(step.pack_id.clone(), step.clone());
                    order.push(step.pack_id.clone());
                }
            }
        }
    }

    // Build final version view (local installed versions overridden by this batch).
    let mut final_versions: BTreeMap<String, String> = local
        .iter()
        .map(|p| (p.id.clone(), p.version.clone()))
        .collect();
    for step in steps.values() {
        final_versions.insert(step.pack_id.clone(), step.resolved_version.clone());
    }

    // Validate compatibility against the post-batch final version view and build real DAG edges.
    let mut dependents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut deps_in_batch: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut indegree: BTreeMap<String, usize> = BTreeMap::new();
    for id in &order {
        dependents.insert(id.clone(), BTreeSet::new());
        deps_in_batch.insert(id.clone(), BTreeSet::new());
        indegree.insert(id.clone(), 0);
    }
    for step in steps.values() {
        for (dep_id, req) in &step.dependencies {
            let satisfied = final_versions
                .get(dep_id)
                .and_then(|v| semver::Version::parse(v).ok())
                .is_some_and(|v| req.matches(&v));
            if !satisfied {
                return Err(InstallBlock::Dependency(format!("{dep_id} {req}")));
            }
            if dep_id != &step.pack_id
                && steps.contains_key(dep_id)
                && dependents
                    .entry(dep_id.clone())
                    .or_default()
                    .insert(step.pack_id.clone())
            {
                deps_in_batch
                    .entry(step.pack_id.clone())
                    .or_default()
                    .insert(dep_id.clone());
                *indegree.entry(step.pack_id.clone()).or_default() += 1;
            }
        }
    }

    let positions: BTreeMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(index, id)| (id.as_str(), index))
        .collect();
    let mut ready = BinaryHeap::new();
    for id in &order {
        if indegree.get(id).copied().unwrap_or(0) == 0 {
            let has_deps = !steps[id].dependencies.is_empty();
            ready.push(Reverse((has_deps, positions[id.as_str()], id.clone())));
        }
    }
    let mut merged = Vec::with_capacity(steps.len());
    let mut merged_deps = Vec::with_capacity(steps.len());
    while let Some(Reverse((_, _, id))) = ready.pop() {
        if let Some(step) = steps.remove(&id) {
            let step_deps = deps_in_batch
                .remove(&id)
                .map(|set| set.into_iter().collect())
                .unwrap_or_default();
            merged.push(step);
            merged_deps.push(step_deps);
        }
        if let Some(next) = dependents.get(&id) {
            for next_id in next {
                if let Some(degree) = indegree.get_mut(next_id) {
                    *degree = degree.saturating_sub(1);
                    if *degree == 0 && steps.contains_key(next_id) {
                        let has_deps = !steps[next_id].dependencies.is_empty();
                        ready.push(Reverse((
                            has_deps,
                            positions[next_id.as_str()],
                            next_id.clone(),
                        )));
                    }
                }
            }
        }
    }
    if merged.len() != indegree.len() {
        return Err(InstallBlock::Dependency(
            "circular dependency between release updates".into(),
        ));
    }
    Ok(InstallPlanBatch {
        steps: merged,
        depends_on: merged_deps,
    })
}

/// Resolve the target's dependency closure against the installed packs and
/// the market index.
///
/// Dependencies already satisfied on disk are leaves. Unsatisfied ones are
/// resolved to the newest host-compatible release satisfying every
/// requirement recorded for them, and their own dependencies are resolved the
/// same way. A cycle or a dependency without a host-compatible release is a
/// hard block; a requirement nothing can satisfy is reported as
/// [`ResolvedDependencyStatus::Missing`] for [`validate_release_with_plan`]
/// to reject.
pub async fn resolve_install_plan(
    target: &ResolvedReleaseDetail,
    registry: &GitHubCapabilityRegistry,
    local: &[CapabilityPackInfo],
) -> Result<InstallPlan, InstallBlock> {
    // Only consult the market when something the target needs is not on disk.
    let index = if target
        .manifest
        .dependencies
        .iter()
        .any(|dependency| !local_satisfies(local, &dependency.id, &dependency.version))
    {
        let outcome = registry.get_index(false).await.map_err(|error| {
            InstallBlock::Dependency(format!("registry index unavailable: {error}"))
        })?;
        Some(outcome.index)
    } else {
        None
    };
    plan_release(target, index.as_deref(), local)
}

fn local_satisfies(
    local: &[CapabilityPackInfo],
    id: &str,
    requirement: &semver::VersionReq,
) -> bool {
    local.iter().any(|pack| {
        pack.id == id
            && semver::Version::parse(&pack.version).is_ok_and(|v| requirement.matches(&v))
    })
}

/// Whether `version` satisfies the textual requirement. An unparsable
/// requirement or version never matches.
fn version_requirement_matches(requirement: &str, version: &str) -> bool {
    semver::VersionReq::parse(requirement)
        .ok()
        .zip(semver::Version::parse(version).ok())
        .is_some_and(|(requirement, version)| requirement.matches(&version))
}

fn is_builtin_pack_id(id: &str) -> bool {
    crate::application::agent::capability_pack_catalog()
        .iter()
        .any(|pack| pack.id == id)
}

/// A market release chosen for a dependency that is not satisfied locally.
#[derive(Clone, Copy)]
struct PlanNode<'a> {
    pack: &'a RegistryPack,
    release: &'a RegistryRelease,
}

impl PartialEq for PlanNode<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.pack.pack_id == other.pack.pack_id
            && self.release.release_id == other.release.release_id
    }
}

impl Eq for PlanNode<'_> {}

/// One traversal of the target's unsatisfied dependency closure.
#[derive(Default)]
struct PlanPass<'a> {
    /// Dependency id → version requirement text → packs that require it.
    constraints: BTreeMap<String, BTreeMap<String, BTreeSet<String>>>,
    /// Dependency ids in discovery order, for stable output.
    discovery: Vec<String>,
    /// Resolved nodes in post-order, so every node follows its dependencies.
    chosen: Vec<(String, PlanNode<'a>)>,
}

impl PlanPass<'_> {
    fn same_as(&self, other: &Self) -> bool {
        self.constraints == other.constraints
            && self.discovery == other.discovery
            && self.chosen.len() == other.chosen.len()
            && self
                .chosen
                .iter()
                .zip(&other.chosen)
                .all(|(a, b)| a.0 == b.0 && a.1 == b.1)
    }

    fn required_by(&self, id: &str) -> Vec<String> {
        self.constraints
            .get(id)
            .map(|requirements| {
                requirements
                    .values()
                    .flatten()
                    .cloned()
                    .collect::<BTreeSet<_>>()
                    .into_iter()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn required_version(&self, id: &str) -> String {
        self.constraints
            .get(id)
            .map(|requirements| {
                requirements
                    .keys()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default()
    }
}

enum Pick<'a> {
    Node(PlanNode<'a>),
    Unsatisfied,
}

struct Planner<'a> {
    index: Option<&'a RegistryIndex>,
    local: &'a [CapabilityPackInfo],
    pass: PlanPass<'a>,
    /// Expansion stack, used to report dependency cycles.
    visiting: Vec<String>,
    visited: BTreeSet<String>,
}

impl<'a> Planner<'a> {
    fn new(index: Option<&'a RegistryIndex>, local: &'a [CapabilityPackInfo]) -> Self {
        Self {
            index,
            local,
            pass: PlanPass::default(),
            visiting: Vec::new(),
            visited: BTreeSet::new(),
        }
    }

    fn run_pass(&mut self, target: &ResolvedReleaseDetail) -> Result<(), InstallBlock> {
        self.pass = PlanPass::default();
        self.visited.clear();
        self.visiting.push(target.pack_id.clone());
        self.visit(&target.manifest, &target.pack_id)?;
        self.visiting.clear();
        Ok(())
    }

    fn visit(
        &mut self,
        manifest: &CapabilityPackManifest,
        parent_id: &str,
    ) -> Result<(), InstallBlock> {
        for dependency in &manifest.dependencies {
            if !self.pass.constraints.contains_key(&dependency.id) {
                self.pass.discovery.push(dependency.id.clone());
            }
            self.pass
                .constraints
                .entry(dependency.id.clone())
                .or_default()
                .entry(dependency.version.to_string())
                .or_default()
                .insert(parent_id.to_owned());
            if self.visiting.contains(&dependency.id) {
                return Err(InstallBlock::Dependency(format!(
                    "circular dependency: {} -> {}",
                    self.visiting.join(" -> "),
                    dependency.id
                )));
            }
            if self.visited.contains(&dependency.id) {
                continue;
            }
            if local_satisfies(self.local, &dependency.id, &dependency.version) {
                self.visited.insert(dependency.id.clone());
                continue;
            }
            let node = match self.pick(&dependency.id)? {
                Pick::Node(node) => node,
                Pick::Unsatisfied => {
                    // Nothing the center can install; treat it as a leaf.
                    self.visited.insert(dependency.id.clone());
                    continue;
                }
            };
            let Some(node_manifest) = node.release.parsed_manifest.as_ref() else {
                self.visited.insert(dependency.id.clone());
                continue;
            };
            self.visited.insert(dependency.id.clone());
            self.visiting.push(dependency.id.clone());
            self.visit(node_manifest, &dependency.id)?;
            self.visiting.pop();
            self.pass.chosen.push((dependency.id.clone(), node));
        }
        Ok(())
    }

    fn pick(&self, id: &str) -> Result<Pick<'a>, InstallBlock> {
        let installed = self.local.iter().find(|p| p.id == id);
        // Built-in packs ship with Tron; the center can neither install nor
        // replace them.
        if installed.is_some_and(|p| p.builtin) || (installed.is_none() && is_builtin_pack_id(id)) {
            return Ok(Pick::Unsatisfied);
        }
        let Some(pack) = self
            .index
            .and_then(|index| index.packs.iter().find(|p| p.pack_id == id))
        else {
            return Ok(Pick::Unsatisfied);
        };
        let requirements: Vec<&str> = self
            .pass
            .constraints
            .get(id)
            .map(|requirements| requirements.keys().map(String::as_str).collect())
            .unwrap_or_default();
        let satisfying: Vec<&'a RegistryRelease> = pack
            .releases
            .iter()
            .filter(|release| {
                release.parsed_manifest.is_some()
                    && requirements.iter().all(|requirement| {
                        version_requirement_matches(requirement, &release.version)
                    })
            })
            .collect();
        if satisfying.is_empty() {
            return Ok(Pick::Unsatisfied);
        }
        let Some(release) = satisfying.iter().copied().find(|release| {
            is_compatible_with_host(
                release.platform_scope,
                &release.platforms,
                release.parsed_manifest.as_ref(),
            )
        }) else {
            let host = current_host_platform();
            return Err(InstallBlock::Platform(format!(
                "{id} ({})",
                host.platform_key
            )));
        };
        // The center only replaces an installed pack with a newer release.
        if installed.is_some_and(|p| !newer(&release.version, &p.version)) {
            return Ok(Pick::Unsatisfied);
        }
        Ok(Pick::Node(PlanNode { pack, release }))
    }

    fn finish(&self, target: &ResolvedReleaseDetail) -> InstallPlan {
        let pass = &self.pass;
        let local = self.local;
        let mut steps = Vec::with_capacity(pass.chosen.len() + 1);
        for (id, node) in &pass.chosen {
            let dependencies = node
                .release
                .parsed_manifest
                .as_ref()
                .map(|m| {
                    m.dependencies
                        .iter()
                        .map(|d| (d.id.clone(), d.version.clone()))
                        .collect()
                })
                .unwrap_or_default();
            steps.push(InstallPlanStep {
                pack_id: id.clone(),
                pack_name: node.pack.name.clone(),
                required_version: pass.required_version(id),
                resolved_version: node.release.version.clone(),
                resolved_release_id: node.release.release_id.clone(),
                action: if local.iter().any(|p| p.id == *id) {
                    InstallPlanAction::Upgrade
                } else {
                    InstallPlanAction::Install
                },
                expected_sha256: Some(node.release.sha256.clone()),
                dependencies,
            });
        }
        steps.push(InstallPlanStep {
            pack_id: target.pack_id.clone(),
            pack_name: target.name.clone(),
            required_version: target.version.clone(),
            resolved_version: target.version.clone(),
            resolved_release_id: target.release_id.clone(),
            action: if local.iter().any(|p| p.id == target.pack_id) {
                InstallPlanAction::Upgrade
            } else {
                InstallPlanAction::Install
            },
            expected_sha256: target.expected_sha256.clone(),
            dependencies: target
                .manifest
                .dependencies
                .iter()
                .map(|d| (d.id.clone(), d.version.clone()))
                .collect(),
        });

        let chosen: BTreeMap<&str, PlanNode<'_>> = pass
            .chosen
            .iter()
            .map(|(id, node)| (id.as_str(), *node))
            .collect();
        let mut ordered: Vec<String> = target
            .manifest
            .dependencies
            .iter()
            .map(|dependency| dependency.id.clone())
            .collect();
        for id in &pass.discovery {
            if !ordered.contains(id) {
                ordered.push(id.clone());
            }
        }
        let dependencies = ordered
            .into_iter()
            .map(|id| self.view(&id, chosen.get(id.as_str()).copied()))
            .collect();
        InstallPlan {
            steps,
            dependencies,
        }
    }

    fn view(&self, id: &str, node: Option<PlanNode<'_>>) -> ResolvedDependencyView {
        let pass = &self.pass;
        let installed = self.local.iter().find(|p| p.id == id);
        let required_version = pass.required_version(id);
        let (name, resolved_version, resolved_release_id, status) = if let Some(node) = node {
            (
                node.pack.name.clone(),
                Some(node.release.version.clone()),
                Some(node.release.release_id.clone()),
                if installed.is_some() {
                    ResolvedDependencyStatus::UpgradeRequired
                } else {
                    ResolvedDependencyStatus::WillInstall
                },
            )
        } else if let Some(pack) = installed.filter(|pack| {
            pass.constraints.get(id).is_some_and(|requirements| {
                requirements
                    .keys()
                    .all(|requirement| version_requirement_matches(requirement, &pack.version))
            })
        }) {
            let release_id = self.index.and_then(|index| {
                index
                    .packs
                    .iter()
                    .find(|p| p.pack_id == id)
                    .and_then(|p| p.releases.iter().find(|r| r.version == pack.version))
                    .map(|r| r.release_id.clone())
            });
            (
                pack.name.clone(),
                Some(pack.version.clone()),
                release_id,
                ResolvedDependencyStatus::Installed,
            )
        } else {
            let name = self
                .index
                .and_then(|index| index.packs.iter().find(|p| p.pack_id == id))
                .map(|p| p.name.clone())
                .or_else(|| installed.map(|p| p.name.clone()))
                .unwrap_or_else(|| id.to_owned());
            (name, None, None, ResolvedDependencyStatus::Missing)
        };
        ResolvedDependencyView {
            pack_id: id.to_owned(),
            name,
            required_by: pass.required_by(id),
            required_version,
            resolved_version,
            resolved_release_id,
            status,
        }
    }
}

fn plan_release(
    target: &ResolvedReleaseDetail,
    index: Option<&RegistryIndex>,
    local: &[CapabilityPackInfo],
) -> Result<InstallPlan, InstallBlock> {
    let mut planner = Planner::new(index, local);
    planner.run_pass(target)?;
    let mut passes = 1;
    while passes < MAX_DEPENDENCY_PASSES {
        let previous = std::mem::take(&mut planner.pass);
        planner.run_pass(target)?;
        if planner.pass.same_as(&previous) {
            break;
        }
        passes += 1;
    }
    if passes == MAX_DEPENDENCY_PASSES {
        tracing::warn!(
            pack = %target.pack_id,
            "dependency resolution did not settle; using the last pass"
        );
    }
    Ok(planner.finish(target))
}
