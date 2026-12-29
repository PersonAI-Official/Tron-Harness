//! Optional pack-owned agent avatar resources (`tron/avatars.json`).
//!
//! A capability pack may declare up to 64 selectable agent avatars by listing
//! `tron/avatars.json` and the referenced image files in `manifest.resources`.
//! Persisted avatar identifiers use the namespaced form `pack:<packId>/<id>`.
//!
//! Validation runs before installation commits (via [`PackContribution`]) and
//! at packaging time (via `validate_capability_pack_dir`). Runtime asset reads
//! look up the reconciled entry in O(log N) and re-verify pack activity and
//! installed SHA-256 checksums before serving bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use eliteforge_agent_capability_runtime::CapabilityPackManifest;
use serde::{Deserialize, Serialize};

use super::host_surfaces::{
    content_type, inside, installed_checksums, relative_path, verify_installed_checksum,
};
use super::*;
use crate::application::agent::{AgentAvatarDescriptor, AgentAvatarProvider};

pub(crate) const RESOURCE_PATH: &str = "tron/avatars.json";
pub(crate) const PACK_AVATAR_SOURCE: &str = "pack";
pub(crate) const PACK_AVATAR_PREFIX: &str = "pack:";
const MAX_AVATARS: usize = 64;
const MAX_AVATAR_ID_LEN: usize = 32;
const MAX_LOCALE_KEY_LEN: usize = 32;
const MAX_LABEL_LEN: usize = 60;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_AVATAR_IMAGE_BYTES: u64 = 2 * 1024 * 1024;

/// Parsed `tron/avatars.json` contribution.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackAvatarsContribution {
    pub version: u32,
    #[serde(default)]
    pub avatars: Vec<PackAvatarDeclaration>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackAvatarDeclaration {
    pub id: String,
    pub label: BTreeMap<String, String>,
    pub file: String,
    #[serde(default)]
    pub pixelated: bool,
}

/// Validated avatar asset bytes ready for HTTP delivery.
pub(crate) struct PackAvatarAsset {
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
struct RegisteredPackAvatar {
    avatar_id: String,
    root: PathBuf,
    file: String,
    content_type: &'static str,
    descriptor: AgentAvatarDescriptor,
}

#[derive(Default)]
struct PackAvatarState {
    by_pack: BTreeMap<String, Vec<RegisteredPackAvatar>>,
    ids: BTreeSet<String>,
}

/// In-memory index of avatars contributed by currently active packs.
/// Implements [`AgentAvatarProvider`] so `AgentManagementService` stays closed
/// to pack-specific logic.
#[derive(Default)]
pub(crate) struct PackAvatarCatalog {
    state: RwLock<PackAvatarState>,
}

impl PackAvatarCatalog {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn replace(&self, by_pack: BTreeMap<String, Vec<RegisteredPackAvatar>>) {
        let ids: BTreeSet<String> = by_pack
            .values()
            .flat_map(|items| items.iter().map(|item| item.descriptor.id.clone()))
            .collect();
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.by_pack = by_pack;
        guard.ids = ids;
    }

    pub(crate) fn remove_pack(&self, pack_id: &str) {
        let mut guard = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(removed) = guard.by_pack.remove(pack_id) {
            for item in removed {
                guard.ids.remove(&item.descriptor.id);
            }
        }
    }

    fn lookup_asset(&self, pack_id: &str, avatar_id: &str) -> Option<(PathBuf, String, &'static str)> {
        let guard = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .by_pack
            .get(pack_id)?
            .iter()
            .find(|item| item.avatar_id == avatar_id)
            .map(|item| (item.root.clone(), item.file.clone(), item.content_type))
    }
}

impl AgentAvatarProvider for PackAvatarCatalog {
    fn list(&self) -> Vec<AgentAvatarDescriptor> {
        let guard = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .by_pack
            .values()
            .flat_map(|items| items.iter().map(|item| item.descriptor.clone()))
            .collect()
    }

    fn contains(&self, avatar_id: &str) -> bool {
        let guard = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.ids.contains(avatar_id)
    }
}

pub(crate) fn format_pack_avatar_id(pack_id: &str, avatar_id: &str) -> String {
    format!("{PACK_AVATAR_PREFIX}{pack_id}/{avatar_id}")
}

fn valid_avatar_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_AVATAR_ID_LEN
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || *ch == b'-' || *ch == b'_')
}

fn valid_pack_id_for_avatar(pack_id: &str) -> Result<(), String> {
    if pack_id.is_empty() || pack_id.contains('/') || pack_id.chars().any(char::is_control) {
        return Err(format!("invalid pack id `{pack_id}` for avatar namespace"));
    }
    Ok(())
}

fn validate_and_normalize_labels(
    map: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let mut normalized = BTreeMap::new();
    for (locale, raw) in map {
        let key = locale.trim();
        if key.is_empty()
            || key != locale
            || key.chars().count() > MAX_LOCALE_KEY_LEN
            || key.chars().any(char::is_control)
        {
            return Err(format!("invalid label locale `{locale}`"));
        }
        let value = raw.trim();
        if value.is_empty() {
            return Err(format!("{key} label is required"));
        }
        if value.chars().count() > MAX_LABEL_LEN {
            return Err(format!("{key} label exceeds {MAX_LABEL_LEN} characters"));
        }
        if value.chars().any(char::is_control) {
            return Err(format!("{key} label contains control characters"));
        }
        normalized.insert(key.to_owned(), value.to_owned());
    }
    for required in ["zh-CN", "en-US"] {
        if !normalized.contains_key(required) {
            return Err(format!("{required} label is required"));
        }
    }
    Ok(normalized)
}

fn image_content_type(file: &str) -> Result<&'static str, String> {
    match content_type(file) {
        Some(mime) if mime.starts_with("image/") => Ok(mime),
        _ => Err(format!(
            "unsupported avatar image type for `{file}` (expected png, jpg, jpeg, gif, webp, svg or ico)"
        )),
    }
}

fn read_bounded_file(path: &Path, max_bytes: u64, label: &str) -> Result<Vec<u8>, String> {
    let metadata = fs::metadata(path).map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err(format!("{label} is not a regular file"));
    }
    if metadata.len() > max_bytes {
        return Err(format!("{label} exceeds size limit"));
    }
    let mut bytes = Vec::with_capacity(metadata.len().min(max_bytes) as usize);
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("{label} exceeds size limit"));
    }
    Ok(bytes)
}

fn validate_contribution(contribution: &mut PackAvatarsContribution) -> Result<(), String> {
    if contribution.version != 1 {
        return Err(format!("unsupported {RESOURCE_PATH} version (expected 1)"));
    }
    if contribution.avatars.len() > MAX_AVATARS {
        return Err(format!(
            "{RESOURCE_PATH} may declare at most {MAX_AVATARS} avatars"
        ));
    }
    let mut seen = BTreeSet::new();
    for avatar in &mut contribution.avatars {
        let id = avatar.id.as_str();
        if !valid_avatar_id(id) || id != id.trim() {
            return Err(format!(
                "invalid avatar id `{id}`: expected 1-{MAX_AVATAR_ID_LEN} lowercase letters, digits, '-' or '_', starting with a letter or digit"
            ));
        }
        if !seen.insert(id.to_owned()) {
            return Err(format!("duplicate avatar id `{id}` in {RESOURCE_PATH}"));
        }
        avatar.label =
            validate_and_normalize_labels(&avatar.label).map_err(|e| format!("avatar `{id}`: {e}"))?;
        relative_path(&avatar.file).map_err(|e| format!("avatar `{id}`: {e}"))?;
        image_content_type(&avatar.file).map_err(|e| format!("avatar `{id}`: {e}"))?;
    }
    Ok(())
}

fn read_contribution_file(
    root: &Path,
    manifest: &CapabilityPackManifest,
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<Option<PackAvatarsContribution>, String> {
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == RESOURCE_PATH)
    {
        return Ok(None);
    }
    let file = inside(root, RESOURCE_PATH)?;
    let bytes = read_bounded_file(&file, MAX_MANIFEST_BYTES, RESOURCE_PATH)?;
    if let Some(checksums) = checksums {
        verify_installed_checksum(RESOURCE_PATH, &bytes, checksums)?;
    }
    let mut contribution: PackAvatarsContribution =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid {RESOURCE_PATH}: {e}"))?;
    validate_contribution(&mut contribution)?;
    Ok(Some(contribution))
}

fn validate_one_avatar_file(
    root: &Path,
    manifest: &CapabilityPackManifest,
    avatar: &PackAvatarDeclaration,
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<&'static str, String> {
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == &avatar.file)
    {
        return Err(format!(
            "avatar `{}` file `{}` must be listed in manifest.resources",
            avatar.id, avatar.file
        ));
    }
    let mime = image_content_type(&avatar.file)?;
    let file = inside(root, &avatar.file)?;
    let label = format!("avatar `{}` file `{}`", avatar.id, avatar.file);
    let bytes = read_bounded_file(&file, MAX_AVATAR_IMAGE_BYTES, &label)?;
    if let Some(checksums) = checksums {
        verify_installed_checksum(&avatar.file, &bytes, checksums)?;
    }
    Ok(mime)
}

/// Validate a pack's avatar contribution before installation commits.
pub(super) fn validate_pack_avatar_import(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<(), String> {
    valid_pack_id_for_avatar(&manifest.id)?;
    let root = crate::shared::path::canonicalize(path).map_err(|e| e.to_string())?;
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == RESOURCE_PATH)
    {
        return Ok(());
    }
    let checksums = installed_checksums(&root)?;
    let Some(contribution) = read_contribution_file(&root, manifest, Some(&checksums))? else {
        return Ok(());
    };
    for avatar in &contribution.avatars {
        validate_one_avatar_file(&root, manifest, avatar, Some(&checksums))?;
    }
    Ok(())
}

/// Packaging-time avatar validation used by `validate_capability_pack_dir`.
pub(super) fn validate_avatars_source(
    root: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<usize, String> {
    valid_pack_id_for_avatar(&manifest.id)?;
    let Some(contribution) = read_contribution_file(root, manifest, None)? else {
        return Ok(0);
    };
    for avatar in &contribution.avatars {
        validate_one_avatar_file(root, manifest, avatar, None)?;
    }
    Ok(contribution.avatars.len())
}

fn encode_path_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

fn build_avatar_url(pack_id: &str, avatar_id: &str, version_tag: &str) -> String {
    format!(
        "/api/v1/capabilities/packs/{}/avatars/{}?v={}",
        encode_path_segment(pack_id),
        encode_path_segment(avatar_id),
        encode_path_segment(version_tag)
    )
}

/// Rebuild the in-memory avatar catalog from active latest installed packs.
pub(super) fn reconcile(
    host: &FrameworkHost,
    installed: &[eliteforge_agent_capability_runtime::InstalledCapabilityPack],
) -> Result<(), String> {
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

    let mut next: BTreeMap<String, Vec<RegisteredPackAvatar>> = BTreeMap::new();
    for (pack_id, pack) in latest {
        if !host.is_pack_active(&pack_id) {
            continue;
        }
        if !pack
            .manifest
            .resources
            .iter()
            .any(|resource| resource == RESOURCE_PATH)
        {
            continue;
        }
        if let Err(error) = valid_pack_id_for_avatar(&pack_id) {
            tracing::warn!(%error, pack = %pack_id, "skipping avatars for unsupported pack id");
            continue;
        }
        let root = match crate::shared::path::canonicalize(&pack.path) {
            Ok(root) => root,
            Err(error) => {
                tracing::warn!(%error, pack = %pack_id, "capability pack root unavailable while loading avatars");
                continue;
            }
        };
        let checksums = match installed_checksums(&root) {
            Ok(checksums) => checksums,
            Err(error) => {
                tracing::warn!(%error, pack = %pack_id, "capability pack checksums unavailable while loading avatars; skipping");
                continue;
            }
        };
        let contribution = match read_contribution_file(&root, &pack.manifest, Some(&checksums)) {
            Ok(Some(contribution)) => contribution,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%error, pack = %pack_id, "invalid capability pack avatars; skipping");
                continue;
            }
        };
        if contribution.avatars.is_empty() {
            continue;
        }
        let mut entries = Vec::with_capacity(contribution.avatars.len());
        for avatar in contribution.avatars {
            let content_type =
                match validate_one_avatar_file(&root, &pack.manifest, &avatar, Some(&checksums)) {
                    Ok(mime) => mime,
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            pack = %pack_id,
                            avatar = %avatar.id,
                            file = %avatar.file,
                            "skipping invalid capability pack avatar"
                        );
                        continue;
                    }
                };
            let version_tag = checksums
                .get(&avatar.file)
                .map(|sum| sum.chars().take(12).collect::<String>())
                .unwrap_or_else(|| pack.manifest.version.to_string());
            entries.push(RegisteredPackAvatar {
                avatar_id: avatar.id.clone(),
                root: root.clone(),
                file: avatar.file,
                content_type,
                descriptor: AgentAvatarDescriptor {
                    id: format_pack_avatar_id(&pack_id, &avatar.id),
                    source: PACK_AVATAR_SOURCE.to_owned(),
                    provider_id: Some(pack_id.clone()),
                    provider_name: Some(pack.manifest.name.clone()),
                    label: avatar.label,
                    image_url: Some(build_avatar_url(&pack_id, &avatar.id, &version_tag)),
                    pixelated: avatar.pixelated,
                },
            });
        }
        if !entries.is_empty() {
            next.insert(pack_id, entries);
        }
    }

    host.0.pack_avatars.replace(next);
    Ok(())
}

impl FrameworkHost {
    /// Return the live pack avatar provider for registration with `AgentManagementService`.
    pub(crate) fn pack_avatar_provider(&self) -> Arc<dyn AgentAvatarProvider> {
        self.0.pack_avatars.clone()
    }

    /// Resolve and checksum-verify one avatar image from an active capability pack.
    pub(crate) fn pack_avatar_asset(
        &self,
        pack_id: &str,
        avatar_id: &str,
    ) -> Result<Option<PackAvatarAsset>, String> {
        if !self.is_pack_active(pack_id) || !valid_avatar_id(avatar_id) {
            return Ok(None);
        }
        let Some((root, file_rel, content_type)) =
            self.0.pack_avatars.lookup_asset(pack_id, avatar_id)
        else {
            return Ok(None);
        };
        let file = inside(&root, &file_rel)?;
        let label = format!("capability pack avatar `{pack_id}/{avatar_id}`");
        let bytes = read_bounded_file(&file, MAX_AVATAR_IMAGE_BYTES, &label)?;
        let checksums = installed_checksums(&root)?;
        verify_installed_checksum(&file_rel, &bytes, &checksums)?;
        Ok(Some(PackAvatarAsset {
            content_type,
            bytes,
        }))
    }
}
