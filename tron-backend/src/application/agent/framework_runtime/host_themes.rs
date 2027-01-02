//! Optional pack-owned appearance themes (`tron/themes.json`).
//!
//! A capability pack may declare up to 16 v3 appearance themes by listing
//! `tron/themes.json`, each referenced `skin.json`, and every local resource
//! file (`css`, `background`, `font`, and any local CSS `url(...)` asset) in
//! `manifest.resources`. Persisted theme identifiers use the namespaced form
//! `pack:<packId>:<skinId>` (without `/`, so URL path segments remain simple).
//!
//! Validation runs before installation commits (via [`PackContribution`]) and
//! at packaging time (via `validate_capability_pack_dir`). Runtime serving is
//! read-only: themes are never copied into `config_dir/skins`, and every
//! resource read re-verifies pack activity and installed SHA-256 checksums.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, Weak};

use eliteforge_agent_capability_runtime::CapabilityPackManifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::host_surfaces::{inside, installed_checksums, relative_path, verify_installed_checksum};
use super::*;
use crate::application::skin::{
    PACK_SKIN_PREFIX, PackSkinProvider, SkinDescriptor, SkinError, SkinSource,
};
use crate::domain::skin::{Skin, resource_mime, valid_resource_path, validate_theme_css};

pub(crate) const RESOURCE_PATH: &str = "tron/themes.json";
const MAX_THEMES: usize = 16;
const MAX_PACK_ID_LEN: usize = 128;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_SKIN_BYTES: u64 = 256 * 1024;
const MAX_CSS_BYTES: u64 = 1024 * 1024;
const MAX_RESOURCE_BYTES: u64 = 20 * 1024 * 1024;

/// Parsed `tron/themes.json` contribution.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackThemesContribution {
    pub version: u32,
    #[serde(default)]
    pub themes: Vec<PackThemeDeclaration>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PackThemeDeclaration {
    pub file: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct RegisteredPackTheme {
    pack_id: String,
    skin_id: String,
    root: PathBuf,
    skin_dir_rel: String,
    descriptor: SkinDescriptor,
}

#[derive(Default)]
struct PackThemeState {
    by_pack: BTreeMap<String, Vec<RegisteredPackTheme>>,
    by_id: BTreeMap<String, RegisteredPackTheme>,
}

/// In-memory index of themes contributed by currently active capability packs.
#[derive(Default)]
pub(crate) struct PackThemeCatalog {
    state: RwLock<PackThemeState>,
    on_change: RwLock<Option<Arc<dyn Fn() + Send + Sync>>>,
}

impl PackThemeCatalog {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn bind_on_change(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        let mut guard = self
            .on_change
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(callback);
    }

    fn notify_change(&self) {
        let callback = self
            .on_change
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(callback) = callback {
            callback();
        }
    }

    fn replace(&self, by_pack: BTreeMap<String, Vec<RegisteredPackTheme>>) {
        let by_id: BTreeMap<String, RegisteredPackTheme> = by_pack
            .values()
            .flat_map(|items| {
                items
                    .iter()
                    .map(|item| (item.descriptor.skin.id.clone(), item.clone()))
            })
            .collect();
        let changed = {
            let mut guard = self
                .state
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let changed = guard.by_pack != by_pack;
            guard.by_pack = by_pack;
            guard.by_id = by_id;
            changed
        };
        if changed {
            self.notify_change();
        }
    }

    pub(crate) fn remove_pack(&self, pack_id: &str) {
        let removed = {
            let mut guard = self
                .state
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(items) = guard.by_pack.remove(pack_id) {
                for item in items {
                    guard.by_id.remove(&item.descriptor.skin.id);
                }
                true
            } else {
                false
            }
        };
        if removed {
            self.notify_change();
        }
    }

    fn list(&self) -> Vec<SkinDescriptor> {
        let guard = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut items: Vec<SkinDescriptor> = guard
            .by_id
            .values()
            .map(|item| item.descriptor.clone())
            .collect();
        items.sort_by(|a, b| {
            a.skin
                .name
                .cmp(&b.skin.name)
                .then_with(|| a.skin.id.cmp(&b.skin.id))
        });
        items
    }

    fn get(&self, id: &str) -> Option<SkinDescriptor> {
        let guard = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.by_id.get(id).map(|item| item.descriptor.clone())
    }

    fn lookup_entry(&self, id: &str) -> Option<(String, String, PathBuf, String)> {
        let guard = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = guard.by_id.get(id)?;
        Some((
            entry.pack_id.clone(),
            entry.skin_id.clone(),
            entry.root.clone(),
            entry.skin_dir_rel.clone(),
        ))
    }
}

struct FrameworkPackSkinProvider {
    host: Weak<Host>,
    catalog: Arc<PackThemeCatalog>,
}

impl PackSkinProvider for FrameworkPackSkinProvider {
    fn list(&self) -> Vec<SkinDescriptor> {
        self.catalog.list()
    }

    fn get(&self, id: &str) -> Option<SkinDescriptor> {
        self.catalog.get(id)
    }

    fn resource(&self, id: &str, path: &str) -> Result<Vec<u8>, SkinError> {
        let Some((pack_id, skin_id, root, skin_dir_rel)) = self.catalog.lookup_entry(id) else {
            return Err(SkinError::NotFound);
        };
        if parse_pack_skin_id(id) != Some((pack_id.as_str(), skin_id.as_str())) {
            return Err(SkinError::Invalid);
        }
        let inner = self.host.upgrade().ok_or(SkinError::NotFound)?;
        let host = FrameworkHost(inner);
        if !host.is_pack_active(&pack_id) {
            return Err(SkinError::NotFound);
        }
        resource_mime(path).ok_or(SkinError::Invalid)?;
        if !valid_resource_path(path) {
            return Err(SkinError::Invalid);
        }
        let pack_rel = join_rel_path(&skin_dir_rel, path).map_err(|_| SkinError::Invalid)?;
        let file = inside(&root, &pack_rel).map_err(|_| SkinError::NotFound)?;
        let max_bytes = if resource_mime(path) == Some("text/css; charset=utf-8") {
            MAX_CSS_BYTES
        } else {
            MAX_RESOURCE_BYTES
        };
        let bytes = read_bounded_file(&file, max_bytes, path).map_err(|_| SkinError::NotFound)?;
        let checksums = installed_checksums(&root).map_err(|_| SkinError::Storage)?;
        verify_installed_checksum(&pack_rel, &bytes, &checksums).map_err(|_| SkinError::Invalid)?;
        Ok(bytes)
    }

    fn bind_on_change(&self, callback: Arc<dyn Fn() + Send + Sync>) {
        self.catalog.bind_on_change(callback);
    }
}

pub(crate) fn format_pack_skin_id(pack_id: &str, skin_id: &str) -> String {
    format!("{PACK_SKIN_PREFIX}{pack_id}:{skin_id}")
}

fn parse_pack_skin_id(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix(PACK_SKIN_PREFIX)?.split_once(':')
}

fn theme_revision(
    pack_version: &str,
    skin_dir_rel: &str,
    checksums: &BTreeMap<String, String>,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(pack_version.as_bytes());
    hasher.update(b"\0");
    hasher.update(skin_dir_rel.as_bytes());
    hasher.update(b"\0");
    let prefix = if skin_dir_rel.is_empty() {
        String::new()
    } else {
        format!("{skin_dir_rel}/")
    };
    for (rel, digest) in checksums {
        if prefix.is_empty() || rel.starts_with(&prefix) {
            hasher.update(rel.as_bytes());
            hasher.update(b"=");
            hasher.update(digest.as_bytes());
            hasher.update(b"\n");
        }
    }
    let hex = format!("{:x}", hasher.finalize());
    hex[..16].to_owned()
}

fn valid_pack_id_for_theme(pack_id: &str) -> Result<(), String> {
    if pack_id.is_empty()
        || pack_id.len() > MAX_PACK_ID_LEN
        || pack_id.contains('/')
        || pack_id.contains(':')
        || pack_id.chars().any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err(format!("invalid pack id `{pack_id}` for theme namespace"));
    }
    Ok(())
}

fn parent_rel_dir(file_rel: &str) -> &str {
    file_rel.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn join_rel_path(dir_rel: &str, path: &str) -> Result<String, String> {
    if dir_rel.is_empty() {
        relative_path(path)?;
        Ok(path.to_owned())
    } else {
        let joined = format!("{dir_rel}/{path}");
        relative_path(&joined)?;
        Ok(joined)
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

fn extract_css_url_refs(css: &str) -> Vec<String> {
    let mut refs = Vec::new();
    let lower = css.to_ascii_lowercase();
    let mut rest = lower.as_str();
    let mut offset = 0usize;
    while let Some(index) = rest.find("url(") {
        let start = offset + index + 4;
        let Some(end_rel) = css[start..].find(')') else {
            break;
        };
        let raw = css[start..start + end_rel].trim().trim_matches(['\'', '"']);
        if !raw.is_empty() {
            refs.push(raw.to_owned());
        }
        offset = start + end_rel + 1;
        rest = &lower[offset..];
    }
    refs
}

fn validate_contribution(contribution: &PackThemesContribution) -> Result<(), String> {
    if contribution.version != 1 {
        return Err(format!("unsupported {RESOURCE_PATH} version (expected 1)"));
    }
    if contribution.themes.len() > MAX_THEMES {
        return Err(format!(
            "{RESOURCE_PATH} may declare at most {MAX_THEMES} themes"
        ));
    }
    let mut seen_files = BTreeSet::new();
    for theme in &contribution.themes {
        relative_path(&theme.file).map_err(|e| format!("theme file `{}`: {e}", theme.file))?;
        if !theme.file.ends_with(".json") {
            return Err(format!("theme file `{}` must be a .json file", theme.file));
        }
        if !seen_files.insert(theme.file.clone()) {
            return Err(format!(
                "duplicate theme file `{}` in {RESOURCE_PATH}",
                theme.file
            ));
        }
    }
    Ok(())
}

fn read_contribution_file(
    root: &Path,
    manifest: &CapabilityPackManifest,
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<Option<PackThemesContribution>, String> {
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
    let contribution: PackThemesContribution =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid {RESOURCE_PATH}: {e}"))?;
    validate_contribution(&contribution)?;
    Ok(Some(contribution))
}

fn require_manifest_resource(
    manifest: &CapabilityPackManifest,
    rel_path: &str,
    context: &str,
) -> Result<(), String> {
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == rel_path)
    {
        return Err(format!(
            "{context} `{rel_path}` must be listed in manifest.resources"
        ));
    }
    Ok(())
}

fn validate_theme_resource(
    root: &Path,
    manifest: &CapabilityPackManifest,
    skin_dir_rel: &str,
    skin_id: &str,
    rel: &str,
    expected_prefix: &str,
    max_bytes: u64,
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<(String, Vec<u8>), String> {
    if !valid_resource_path(rel) {
        return Err(format!("theme `{skin_id}` invalid resource path `{rel}`"));
    }
    let mime = resource_mime(rel).ok_or_else(|| {
        format!("theme `{skin_id}` unsupported resource file type `{rel}`")
    })?;
    if !mime.starts_with(expected_prefix) {
        return Err(format!(
            "theme `{skin_id}` resource `{rel}` has unexpected MIME type `{mime}`"
        ));
    }
    let pack_rel = join_rel_path(skin_dir_rel, rel)
        .map_err(|e| format!("theme `{skin_id}` resource `{rel}`: {e}"))?;
    require_manifest_resource(manifest, &pack_rel, &format!("theme `{skin_id}` resource"))?;
    let file = inside(root, &pack_rel)
        .map_err(|e| format!("theme `{skin_id}` resource `{pack_rel}`: {e}"))?;
    let bytes = read_bounded_file(&file, max_bytes, &pack_rel)?;
    if let Some(checksums) = checksums {
        verify_installed_checksum(&pack_rel, &bytes, checksums)?;
    }
    Ok((pack_rel, bytes))
}

fn validate_one_theme(
    root: &Path,
    manifest: &CapabilityPackManifest,
    declaration: &PackThemeDeclaration,
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<(String, Skin), String> {
    require_manifest_resource(manifest, &declaration.file, "theme file")?;
    let skin_file = inside(root, &declaration.file)?;
    let bytes = read_bounded_file(&skin_file, MAX_SKIN_BYTES, &declaration.file)?;
    if let Some(checksums) = checksums {
        verify_installed_checksum(&declaration.file, &bytes, checksums)?;
    }
    let skin: Skin = serde_json::from_slice(&bytes)
        .map_err(|e| format!("invalid theme file `{}`: {e}", declaration.file))?;
    if skin.version != 3 {
        return Err(format!(
            "theme `{}` in `{}` has unsupported protocol version {} (expected 3)",
            skin.id, declaration.file, skin.version
        ));
    }
    if !skin.validate() {
        return Err(format!(
            "theme `{}` in `{}` failed skin validation",
            skin.id, declaration.file
        ));
    }

    let skin_dir_rel = parent_rel_dir(&declaration.file).to_owned();
    let skin_dir_abs = skin_file.parent().unwrap_or(root);

    for (resource, expected_prefix, max_bytes) in [
        (&skin.resources.background, "image/", MAX_RESOURCE_BYTES),
        (&skin.resources.font, "font/", MAX_RESOURCE_BYTES),
    ] {
        if let Some(path) = resource {
            if path.starts_with("https://") {
                continue;
            }
            validate_theme_resource(
                root,
                manifest,
                &skin_dir_rel,
                &skin.id,
                path,
                expected_prefix,
                max_bytes,
                checksums,
            )?;
        }
    }

    if let Some(css_rel) = &skin.resources.css {
        let (_, css_bytes) = validate_theme_resource(
            root,
            manifest,
            &skin_dir_rel,
            &skin.id,
            css_rel,
            "text/css",
            MAX_CSS_BYTES,
            checksums,
        )?;
        let css_text = String::from_utf8(css_bytes).map_err(|_| {
            format!("theme `{}` CSS `{css_rel}` must be valid UTF-8", skin.id)
        })?;
        validate_theme_css(&css_text, &skin_dir_abs).map_err(|reason| {
            format!("theme `{}` CSS `{css_rel}` rejected: {reason}", skin.id)
        })?;
        for url_ref in extract_css_url_refs(&css_text) {
            validate_theme_resource(
                root,
                manifest,
                &skin_dir_rel,
                &skin.id,
                &url_ref,
                "",
                MAX_RESOURCE_BYTES,
                checksums,
            )?;
        }
    }

    Ok((skin_dir_rel, skin))
}

/// Validate a pack's theme contribution before installation commits.
pub(super) fn validate_pack_theme_import(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<(), String> {
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == RESOURCE_PATH)
    {
        return Ok(());
    }
    valid_pack_id_for_theme(&manifest.id)?;
    let root = crate::shared::path::canonicalize(path).map_err(|e| e.to_string())?;
    let checksums = installed_checksums(&root)?;
    let Some(contribution) = read_contribution_file(&root, manifest, Some(&checksums))? else {
        return Ok(());
    };
    let mut seen_ids = BTreeSet::new();
    for theme in &contribution.themes {
        let (_, skin) = validate_one_theme(&root, manifest, theme, Some(&checksums))?;
        if !seen_ids.insert(skin.id.clone()) {
            return Err(format!(
                "duplicate theme id `{}` in {RESOURCE_PATH}",
                skin.id
            ));
        }
    }
    Ok(())
}

/// Packaging-time theme validation used by `validate_capability_pack_dir`.
pub(super) fn validate_themes_source(
    root: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<usize, String> {
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == RESOURCE_PATH)
    {
        return Ok(0);
    }
    valid_pack_id_for_theme(&manifest.id)?;
    let root = crate::shared::path::canonicalize(root).map_err(|e| e.to_string())?;
    let Some(contribution) = read_contribution_file(&root, manifest, None)? else {
        return Ok(0);
    };
    let mut seen_ids = BTreeSet::new();
    for theme in &contribution.themes {
        let (_, skin) = validate_one_theme(&root, manifest, theme, None)?;
        if !seen_ids.insert(skin.id.clone()) {
            return Err(format!(
                "duplicate theme id `{}` in {RESOURCE_PATH}",
                skin.id
            ));
        }
    }
    Ok(contribution.themes.len())
}

/// Rebuild the in-memory theme catalog from active latest installed packs.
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

    let mut next: BTreeMap<String, Vec<RegisteredPackTheme>> = BTreeMap::new();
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
        if let Err(error) = valid_pack_id_for_theme(&pack_id) {
            tracing::warn!(%error, pack = %pack_id, "skipping themes for unsupported pack id");
            continue;
        }
        let root = match crate::shared::path::canonicalize(&pack.path) {
            Ok(root) => root,
            Err(error) => {
                tracing::warn!(%error, pack = %pack_id, "capability pack root unavailable while loading themes");
                continue;
            }
        };
        let checksums = match installed_checksums(&root) {
            Ok(checksums) => checksums,
            Err(error) => {
                tracing::warn!(%error, pack = %pack_id, "capability pack checksums unavailable while loading themes; skipping");
                continue;
            }
        };
        let contribution = match read_contribution_file(&root, &pack.manifest, Some(&checksums)) {
            Ok(Some(contribution)) => contribution,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(%error, pack = %pack_id, "invalid capability pack themes; skipping");
                continue;
            }
        };
        if contribution.themes.is_empty() {
            continue;
        }
        let mut seen_ids = BTreeSet::new();
        let mut entries = Vec::with_capacity(contribution.themes.len());
        for theme in &contribution.themes {
            let (skin_dir_rel, mut skin) =
                match validate_one_theme(&root, &pack.manifest, theme, Some(&checksums)) {
                    Ok(value) => value,
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            pack = %pack_id,
                            file = %theme.file,
                            "skipping invalid capability pack theme"
                        );
                        continue;
                    }
                };
            if !seen_ids.insert(skin.id.clone()) {
                tracing::warn!(pack = %pack_id, theme = %skin.id, "skipping duplicate theme id in pack");
                continue;
            }
            let skin_id = skin.id.clone();
            skin.id = format_pack_skin_id(&pack_id, &skin_id);
            let revision = theme_revision(
                &pack.manifest.version.to_string(),
                &skin_dir_rel,
                &checksums,
            );
            entries.push(RegisteredPackTheme {
                pack_id: pack_id.clone(),
                skin_id,
                root: root.clone(),
                skin_dir_rel,
                descriptor: SkinDescriptor {
                    skin,
                    source: SkinSource::Pack,
                    provider_id: Some(pack_id.clone()),
                    provider_name: Some(pack.manifest.name.clone()),
                    revision: Some(revision),
                },
            });
        }
        if !entries.is_empty() {
            next.insert(pack_id, entries);
        }
    }

    host.0.pack_themes.replace(next);
    Ok(())
}

impl FrameworkHost {
    /// Return the live pack theme provider for binding into `SkinService`.
    pub(crate) fn pack_theme_provider(&self) -> Arc<dyn PackSkinProvider> {
        Arc::new(FrameworkPackSkinProvider {
            host: Arc::downgrade(&self.0),
            catalog: self.0.pack_themes.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_file(root: &Path, rel: &str, bytes: &[u8]) -> String {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        let digest = Sha256::digest(bytes);
        format!("{digest:x}")
    }

    fn minimal_skin_json(id: &str, css: Option<&str>) -> Vec<u8> {
        let palette = serde_json::json!({
            "--color-background": "#efefef",
            "--color-on-surface": "#111111",
            "--color-primary": "#333333",
            "--color-on-primary": "#ffffff",
        });
        serde_json::to_vec_pretty(&serde_json::json!({
            "id": id,
            "name": "Demo Theme",
            "version": 3,
            "variants": {
                "light": palette,
                "dark": palette,
            },
            "resources": {
                "css": css,
            }
        }))
        .unwrap()
    }

    #[test]
    fn validates_nested_and_root_theme_declarations() {
        let dir = tempfile::tempdir().unwrap();
        let themes_json = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "themes": [
                { "file": "themes/demo/skin.json" },
                { "file": "skin.json" }
            ]
        }))
        .unwrap();
        let mut checksums: BTreeMap<String, String> = BTreeMap::new();
        checksums.insert(
            "tron/themes.json".into(),
            write_file(dir.path(), "tron/themes.json", &themes_json),
        );
        checksums.insert(
            "themes/demo/skin.json".into(),
            write_file(
                dir.path(),
                "themes/demo/skin.json",
                &minimal_skin_json("demo-nested", Some("assets/demo.css")),
            ),
        );
        checksums.insert(
            "themes/demo/assets/demo.css".into(),
            write_file(
                dir.path(),
                "themes/demo/assets/demo.css",
                b"[data-theme-part=\"card\"] { border-radius: 2px; }",
            ),
        );
        checksums.insert(
            "skin.json".into(),
            write_file(dir.path(), "skin.json", &minimal_skin_json("demo-root", None)),
        );
        let checksum_bytes = serde_json::to_vec(&checksums).unwrap();
        fs::write(dir.path().join("checksums.json"), checksum_bytes).unwrap();

        let manifest: CapabilityPackManifest = serde_json::from_value(serde_json::json!({
            "manifest_version": 1,
            "id": "tron.demo-themes",
            "name": "Demo Themes",
            "category": "themes",
            "platform": "any",
            "runtime": "declarative",
            "description": { "zh-CN": "示例主题", "en": "Demo themes" },
            "version": "0.1.0",
            "framework": "^1.2.0",
            "resources": [
                "tron/themes.json",
                "themes/demo/skin.json",
                "themes/demo/assets/demo.css",
                "skin.json"
            ]
        }))
        .unwrap();

        assert_eq!(validate_themes_source(dir.path(), &manifest).unwrap(), 2);
        validate_pack_theme_import(dir.path(), &manifest).unwrap();
    }

    #[test]
    fn rejects_unlisted_css_resource() {
        let dir = tempfile::tempdir().unwrap();
        let themes_json = serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "themes": [{ "file": "themes/demo/skin.json" }]
        }))
        .unwrap();
        write_file(dir.path(), "tron/themes.json", &themes_json);
        write_file(
            dir.path(),
            "themes/demo/skin.json",
            &minimal_skin_json("demo-nested", Some("assets/demo.css")),
        );
        write_file(
            dir.path(),
            "themes/demo/assets/demo.css",
            b"[data-theme-part=\"card\"] { border-radius: 2px; }",
        );

        let manifest: CapabilityPackManifest = serde_json::from_value(serde_json::json!({
            "manifest_version": 1,
            "id": "tron.demo-themes",
            "name": "Demo Themes",
            "category": "themes",
            "platform": "any",
            "runtime": "declarative",
            "description": { "zh-CN": "示例主题", "en": "Demo themes" },
            "version": "0.1.0",
            "framework": "^1.2.0",
            "resources": [
                "tron/themes.json",
                "themes/demo/skin.json"
            ]
        }))
        .unwrap();

        let err = validate_themes_source(dir.path(), &manifest).unwrap_err();
        assert!(err.contains("manifest.resources"), "unexpected error: {err}");
    }
}
