//! Join the GitHub registry catalog to this profile's installed runtime, before paging local filters.
use crate::application::{
    agent::{
        CapabilityPackInfo, FrameworkHost, query_installed_capability_packs_with_uninstalled,
    },
    capability::{
        error::CapabilityCenterError,
        github_registry::{
            GitHubCapabilityRegistry, PlatformScope, PlatformTarget, RegistryPack,
            ResolvedReleaseDetail, current_host_platform, derive_platform_metadata,
            is_compatible_with_host,
        },
    },
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CenterStatus {
    #[default]
    All,
    Installed,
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
    pub installed_version: Option<String>,
    pub enabled: bool,
    pub last_error: Option<String>,
    pub builtin: bool,
    pub update_available: bool,
    pub update_check_failed: bool,
    pub file_size: Option<u64>,
    pub downloads: Option<u64>,
    pub stars: Option<u64>,
    pub repo_url: Option<String>,
    pub platform_scope: PlatformScope,
    pub platforms: Vec<PlatformTarget>,
    pub compatible_with_current_platform: bool,
}

impl CenterPack {
    pub fn from_registry_pack(
        pack: &RegistryPack,
        local: Option<&CapabilityPackInfo>,
        last_error: Option<String>,
    ) -> Self {
        let latest = &pack.releases[0];
        let update_available =
            local.is_some_and(|p| !p.builtin && newer(&latest.version, &p.version));
        let compatible = is_compatible_with_host(
            latest.platform_scope,
            &latest.platforms,
            latest.parsed_manifest.as_ref(),
        );
        Self {
            pack_id: pack.pack_id.clone(),
            release_id: Some(latest.release_id.clone()),
            name: pack.name.clone(),
            description: pack.description.clone(),
            author: pack.author.clone(),
            version: latest.version.clone(),
            source: pack.source.clone(),
            category: pack.category.clone(),
            installed_version: local.map(|p| p.version.clone()),
            enabled: local.is_some_and(|p| p.effective),
            last_error: last_error.or_else(|| local.and_then(|p| p.last_error.clone())),
            builtin: local.is_some_and(|p| p.builtin),
            update_available,
            update_check_failed: false,
            file_size: Some(latest.file_size),
            downloads: latest.downloads,
            stars: pack.stars,
            repo_url: Some(pack.repo_url.clone()),
            platform_scope: latest.platform_scope,
            platforms: latest.platforms.clone(),
            compatible_with_current_platform: compatible,
        }
    }

    pub fn from_resolved_detail(
        detail: &ResolvedReleaseDetail,
        local: Option<&CapabilityPackInfo>,
    ) -> Self {
        let update_available =
            local.is_some_and(|p| !p.builtin && newer(&detail.version, &p.version));
        Self {
            pack_id: detail.pack_id.clone(),
            release_id: Some(detail.release_id.clone()),
            name: detail.name.clone(),
            description: detail.description.clone(),
            author: detail.author.clone(),
            version: detail.version.clone(),
            source: detail.source.clone(),
            category: detail.category.clone(),
            installed_version: local.map(|p| p.version.clone()),
            enabled: local.is_some_and(|p| p.effective),
            last_error: local.and_then(|p| p.last_error.clone()),
            builtin: local.is_some_and(|p| p.builtin),
            update_available,
            update_check_failed: false,
            file_size: Some(detail.file_size),
            downloads: detail.downloads,
            stars: detail.stars,
            repo_url: Some(detail.repo_url.clone()),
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
            category: pack.category,
            installed_version: Some(pack.version),
            enabled: pack.effective,
            last_error: pack.last_error,
            builtin,
            update_available: false,
            update_check_failed: failed,
            file_size: None,
            downloads: None,
            stars: None,
            repo_url: None,
            platform_scope,
            platforms,
            compatible_with_current_platform: compatible,
        }
    }

    fn uninstalled_builtin(pack: CapabilityPackInfo) -> Self {
        Self {
            pack_id: pack.id,
            release_id: None,
            name: pack.name,
            description: pack.description,
            author: pack.provider,
            version: pack.version,
            source: "official".into(),
            category: pack.category,
            installed_version: None,
            enabled: false,
            last_error: None,
            builtin: true,
            update_available: false,
            update_check_failed: false,
            file_size: None,
            downloads: None,
            stars: None,
            repo_url: None,
            platform_scope: PlatformScope::Universal,
            platforms: vec![],
            compatible_with_current_platform: true,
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
    let uninstalled = host.uninstalled_builtin_packs();
    let errors = host.pack_errors();
    let mut records = tokio::task::spawn_blocking(move || {
        query_installed_capability_packs_with_uninstalled(&root, &locale, false, None, &uninstalled)
    })
    .await
    .map_err(|_| CapabilityCenterError::StorageFailed)?
    .map_err(|_| CapabilityCenterError::StorageFailed)?;
    records.retain(|p| p.kind == "capability");
    for pack in &mut records {
        pack.effective = host.is_pack_active(&pack.id);
        pack.last_error = errors.get(&pack.id).cloned();
    }
    Ok(records)
}

async fn local_pack_platform(
    host: &FrameworkHost,
    pack: &CapabilityPackInfo,
) -> (PlatformScope, Vec<PlatformTarget>, bool) {
    if pack.builtin {
        return (PlatformScope::Universal, vec![], true);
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
            return (scope, platforms, compatible);
        }
        (PlatformScope::Universal, vec![], true)
    })
    .await
    .unwrap_or((PlatformScope::Universal, vec![], true))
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
            .is_some_and(|s| !matches!(s.as_str(), "official" | "third_party"))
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
                );
                // The store only lists packs that can run on this host (or are
                // universal); platform-specific packs for other hosts stay hidden.
                if record.compatible_with_current_platform {
                    records.push(record);
                }
            }
            let uninstalled = host.uninstalled_builtin_packs();
            let dir = host.pack_root().to_path_buf();
            let loc = locale.to_owned();
            if let Ok(Ok(all_builtins)) = tokio::task::spawn_blocking(move || {
                crate::application::agent::query_installed_capability_packs(
                    &dir, &loc, false, None,
                )
            })
            .await
            {
                for pack in all_builtins {
                    if !pack.builtin
                        || !uninstalled.contains(&pack.id)
                        || records.iter().any(|r| r.pack_id == pack.id)
                    {
                        continue;
                    }
                    records.push(CenterPack::uninstalled_builtin(pack));
                }
            }
        }
        CenterStatus::Installed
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
                    ));
                    continue;
                }
                if let Some(remote_pack) = remote.iter().find(|r| r.pack_id == pack.id) {
                    records.push(CenterPack::from_registry_pack(
                        remote_pack,
                        Some(&pack),
                        errors.get(&pack.id).cloned(),
                    ));
                } else {
                    let (scope, platforms, compatible) = local_pack_platform(host, &pack).await;
                    records.push(CenterPack::local(
                        pack,
                        incomplete,
                        scope,
                        platforms,
                        compatible,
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
        (query.status != CenterStatus::Updatable || r.update_available)
            && query.source.as_ref().is_none_or(|s| &r.source == s)
            && query
                .category
                .as_ref()
                .is_none_or(|c| r.category.as_ref() == Some(c))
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

pub fn validate_release(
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
    for dependency in &manifest.dependencies {
        if !local.iter().any(|p| {
            p.id == dependency.id
                && semver::Version::parse(&p.version).is_ok_and(|v| dependency.version.matches(&v))
        }) {
            return Err(InstallBlock::Dependency(format!(
                "{} {}",
                dependency.id, dependency.version
            )));
        }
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
