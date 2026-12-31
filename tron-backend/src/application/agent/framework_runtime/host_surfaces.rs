//! Capability surface manifest (`tron/surfaces.json`) parsing, validation,
//! asset resolution and runtime dispatch (tools / Tier 3 backend calls).
//!
//! This replaces the legacy `tron/pages.json` path entirely: there is no
//! compatibility reader. A pack that has no `tron/surfaces.json` resource is
//! simply omitted from the surface catalog.
use super::*;
#[path = "surface_tool_tiers.rs"]
mod surface_tool_tiers;
#[path = "page_validation.rs"]
mod validation;
use crate::application::capability::CapabilityResourceKind;
use crate::application::capability::surface_runtime::{SurfaceToolExecution, SurfaceToolInfo};
use base64::Engine;
use eliteforge_agent_capability_runtime::CapabilityPackManifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Component;
use surface_tool_tiers::{SURFACE_TOOL_TIERS, SurfaceToolContext, SurfaceToolInvocation};

pub const SURFACES_RESOURCE_PATH: &str = "tron/surfaces.json";
pub const MAX_SURFACES: usize = 32;
pub const MAX_JS_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_CSS_BYTES: u64 = 1024 * 1024;
pub const MAX_SURFACE_ASSET_BYTES: usize = 16 * 1024 * 1024;
const MAX_SURFACE_ASSET_FILES: usize = 256;
const MAX_SURFACES_FILE_BYTES: u64 = 1024 * 1024;

const ALLOWED_MESSAGE_ROLES: &[&str] = &["user", "assistant"];

/// How the host composes multiple surfaces declared for the same slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceSlotCombination {
    /// One surface per route / tab key; declaration order resolves ties.
    Keyed,
    /// Every declared surface renders in `order`.
    List,
    /// Order-sensitive matcher chain; the first match wins and later entries
    /// act as fallbacks (for example `chat.tool-card`).
    Chain,
}

/// Navigation contribution kind that targets a slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceNavigationTarget {
    PackPage,
    Widget,
}

/// Optional `CapabilitySurface` fields whose validity depends on the slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceSlotField {
    KeepAlive,
    Scopes,
    MatchTools,
    MessageRoles,
    Placement,
}

/// Declarative description of one host surface slot.
///
/// All slot-specific facts — combination mode, accepted `mode` values, the
/// optional fields the slot understands, accepted scopes / placements, the
/// navigation menu type that targets it and whether it is a routed page or a
/// catalog page — live in [`SURFACE_SLOT_SPECS`]. Adding or changing a slot is
/// a data edit instead of another `slot == "..."` branch.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceSlotSpec {
    /// Slot id accepted in `tron/surfaces.json`.
    pub slot: &'static str,
    /// How the host composes multiple surfaces declared for this slot.
    pub combination: SurfaceSlotCombination,
    /// Accepted `mode` values for a surface in this slot.
    pub modes: &'static [&'static str],
    /// Optional surface fields this slot understands (others are rejected).
    pub fields: &'static [SurfaceSlotField],
    /// Accepted `scopes` values when `Scopes` is an allowed field (`&[]`
    /// means the slot does not accept scopes at all).
    pub scopes: &'static [&'static str],
    /// Accepted `placement` values when `Placement` is an allowed field.
    pub placements: &'static [&'static str],
    /// Navigation contribution kind that may target this slot.
    pub navigation: Option<SurfaceNavigationTarget>,
    /// Catalog entry kind emitted for surfaces in this slot, if any.
    pub catalog_kind: Option<&'static str>,
    /// Whether the slot is a routed capability page (`page`).
    pub page: bool,
}

impl SurfaceSlotSpec {
    /// True when a surface in this slot may use `mode`.
    pub fn allows_mode(&self, mode: &str) -> bool {
        self.modes.contains(&mode)
    }

    /// True when a surface in this slot may set the optional `field`.
    pub fn allows_field(&self, field: SurfaceSlotField) -> bool {
        self.fields.contains(&field)
    }

    /// True when a navigation menu of `target` kind may point at this slot.
    pub fn is_navigation_target(&self, target: SurfaceNavigationTarget) -> bool {
        self.navigation == Some(target)
    }
}

/// Single source of truth for the 11 Tron host slots (see `tron-surfaces.md`).
pub const SURFACE_SLOT_SPECS: &[SurfaceSlotSpec] = &[
    SurfaceSlotSpec {
        slot: "page",
        combination: SurfaceSlotCombination::Keyed,
        modes: &["native", "iframe"],
        fields: &[SurfaceSlotField::KeepAlive],
        scopes: &[],
        placements: &[],
        navigation: Some(SurfaceNavigationTarget::PackPage),
        catalog_kind: Some("Page"),
        page: true,
    },
    SurfaceSlotSpec {
        slot: "sidebar.widget",
        combination: SurfaceSlotCombination::Keyed,
        modes: &["native"],
        fields: &[],
        scopes: &[],
        placements: &[],
        navigation: Some(SurfaceNavigationTarget::Widget),
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "topbar.action",
        combination: SurfaceSlotCombination::List,
        modes: &["native"],
        fields: &[],
        scopes: &[],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "right-panel.tab",
        combination: SurfaceSlotCombination::Keyed,
        modes: &["native"],
        fields: &[SurfaceSlotField::Scopes],
        scopes: &["global", "chat", "topic", "task"],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "bottom-panel.tab",
        combination: SurfaceSlotCombination::Keyed,
        modes: &["native"],
        fields: &[],
        scopes: &[],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "shell.overlay",
        combination: SurfaceSlotCombination::List,
        modes: &["native"],
        fields: &[],
        scopes: &[],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "workspace.home",
        combination: SurfaceSlotCombination::List,
        modes: &["native"],
        fields: &[],
        scopes: &[],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "settings.page",
        combination: SurfaceSlotCombination::Keyed,
        modes: &["native"],
        fields: &[],
        scopes: &[],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "chat.composer.action",
        combination: SurfaceSlotCombination::List,
        modes: &["native"],
        fields: &[],
        scopes: &[],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "chat.tool-card",
        combination: SurfaceSlotCombination::Chain,
        modes: &["native"],
        fields: &[SurfaceSlotField::MatchTools],
        scopes: &[],
        placements: &[],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
    SurfaceSlotSpec {
        slot: "chat.message.action",
        combination: SurfaceSlotCombination::List,
        modes: &["native"],
        fields: &[SurfaceSlotField::MessageRoles, SurfaceSlotField::Placement],
        scopes: &[],
        placements: &["actions", "addon"],
        navigation: None,
        catalog_kind: None,
        page: false,
    },
];

/// Look up the declarative spec for a slot id.
pub fn surface_slot_spec(slot: &str) -> Option<&'static SurfaceSlotSpec> {
    SURFACE_SLOT_SPECS.iter().find(|spec| spec.slot == slot)
}

/// True when `surface` belongs to the slot that hosts the given navigation
/// target (`PackPage` → `page`, `Widget` → `sidebar.widget`).
pub fn surface_matches_navigation(
    surface: &CapabilitySurface,
    target: SurfaceNavigationTarget,
) -> bool {
    surface
        .slot_spec()
        .is_some_and(|spec| spec.is_navigation_target(target))
}

fn default_surface_mode() -> String {
    "native".into()
}
fn default_surface_order() -> i64 {
    100
}
fn default_surface_placement() -> String {
    "actions".into()
}

/// One declared UI surface. Serialized to the frontend as
/// `CapabilitySurfaceDescriptor` (camelCase keys).
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CapabilitySurface {
    pub id: String,
    pub slot: String,
    #[serde(default = "default_surface_mode")]
    pub mode: String,
    pub title: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default = "default_surface_order")]
    pub order: i64,
    #[serde(default)]
    pub keep_alive: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub match_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_roles: Vec<String>,
    #[serde(default = "default_surface_placement")]
    pub placement: String,
    /// Only valid on `mode: "iframe"` surfaces: pack-relative HTML entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
}

impl CapabilitySurface {
    /// The declarative description of this surface's slot (if known).
    pub fn slot_spec(&self) -> Option<&'static SurfaceSlotSpec> {
        surface_slot_spec(&self.slot)
    }

    pub fn is_page(&self) -> bool {
        self.slot_spec().is_some_and(|spec| spec.page)
    }

    pub fn is_iframe(&self) -> bool {
        self.mode == "iframe"
    }

    /// Locale-aware display title with a deterministic fallback chain:
    /// requested locale (with `en`/`zh-CN` aliases) → `zh-CN` → `en-US` → id.
    pub fn title_for(&self, locale: &str) -> String {
        let normalized = locale.trim().to_ascii_lowercase();
        let candidates: Vec<&str> = if normalized.starts_with("en") {
            vec!["en-US", "en", "zh-CN"]
        } else {
            vec!["zh-CN", "zh", "en-US", "en"]
        };
        for key in candidates {
            if let Some(value) = self.title.get(key)
                && !value.trim().is_empty() {
                    return value.clone();
                }
        }
        self.title
            .values()
            .find(|value| !value.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| self.id.clone())
    }
}

/// Parsed and validated `tron/surfaces.json`.
#[derive(Clone, Debug)]
pub struct CapabilitySurfacesManifest {
    pub version: u32,
    pub entry: Option<String>,
    pub style: Option<String>,
    pub permissions: Vec<String>,
    pub surfaces: Vec<CapabilitySurface>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SurfacesFile {
    version: u32,
    #[serde(default)]
    entry: Option<String>,
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    permissions: Vec<String>,
    surfaces: Vec<CapabilitySurface>,
}

impl From<SurfacesFile> for CapabilitySurfacesManifest {
    fn from(file: SurfacesFile) -> Self {
        Self {
            version: file.version,
            entry: file.entry,
            style: file.style,
            permissions: file.permissions,
            surfaces: file.surfaces,
        }
    }
}

/// One servable surface asset.
#[derive(Clone, Debug)]
pub struct SurfaceAsset {
    pub path: String,
    pub content_type: &'static str,
    pub bytes: Vec<u8>,
}

/// Iframe page bundle returned by `GET .../surfaces/{surface}`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceIframeBundle {
    pub pack_id: String,
    pub version: String,
    pub digest: String,
    pub surface_id: String,
    pub title: BTreeMap<String, String>,
    pub entry: String,
    /// base64 (STANDARD) keyed by pack-relative path.
    pub assets: BTreeMap<String, String>,
}

/// Catalog entry for one active pack with a validated surfaces manifest.
#[derive(Clone, Debug)]
pub struct SurfacePackEntry {
    pub pack_id: String,
    pub name: String,
    pub version: String,
    pub digest: String,
    pub entry: Option<String>,
    pub style: Option<String>,
    pub surfaces: Vec<CapabilitySurface>,
    pub permissions: Vec<String>,
    pub agents: Vec<super::host_agents::CapabilityPackAgentInfo>,
}

pub(super) fn relative_path(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 512
        || value.contains(['\\', ':', '?', '#', '%', '\0'])
        || Path::new(value).is_absolute()
        || Path::new(value)
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(format!("invalid capability surface resource path: {value}"));
    }
    Ok(())
}

pub(super) fn inside(root: &Path, name: &str) -> Result<PathBuf, String> {
    inside_entry(root, name, true)
}

/// Same path walk as [`inside`] but the leaf must be a directory (used for
/// skill roots declared in `manifest.skills`).
fn inside_directory(root: &Path, name: &str) -> Result<PathBuf, String> {
    inside_entry(root, name, false)
}

fn inside_entry(root: &Path, name: &str, expect_file: bool) -> Result<PathBuf, String> {
    relative_path(name)?;
    // Walk every path segment: a symlink anywhere on the way (not only the
    // leaf) would let a pack point a declared asset at another file.
    let mut components = Vec::new();
    for component in Path::new(name).components() {
        match component {
            Component::Normal(part) => components.push(part.to_string_lossy().into_owned()),
            _ => return Err(format!("invalid capability surface resource path: {name}")),
        }
    }
    let mut current = root.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let metadata = fs::symlink_metadata(&current).map_err(|error| {
            format!("capability surface resource `{name}` is unavailable: {error}")
        })?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "capability surface symlinks are not supported: {name}"
            ));
        }
        if index + 1 == components.len() {
            if expect_file && !metadata.is_file() {
                return Err(format!("capability surface resource is not a file: {name}"));
            }
            if !expect_file && !metadata.is_dir() {
                return Err(format!(
                    "capability surface resource is not a directory: {name}"
                ));
            }
        } else if !metadata.is_dir() {
            return Err(format!(
                "capability surface resource parent is not a directory: {name}"
            ));
        }
    }
    let path = crate::shared::path::canonicalize(&current).map_err(|error| error.to_string())?;
    if !path.starts_with(root) {
        return Err(format!(
            "capability surface resource escapes the package root: {name}"
        ));
    }
    Ok(path)
}

fn surface_roots(_surfaces: &[CapabilitySurface]) -> Vec<String> {
    // Every servable asset lives under `ui/`. Iframe entries are validated to
    // start with `ui/` too, so a declaration can never widen the served root to
    // other pack files (for example `tron/*.json`).
    vec!["ui/".to_owned()]
}

fn under_root(name: &str, root: &str) -> bool {
    name.len() > root.len() && name.starts_with(root)
}

/// Installed payload hashes written by the capability pack manager. The
/// manager verifies them at install/load time; the runtime asset path checks
/// them again per request so a file changed on disk after installation is
/// never served to a capability surface.
pub(super) fn installed_checksums(root: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = inside(root, "checksums.json")?;
    let raw = fs::read(&path).map_err(|error| error.to_string())?;
    serde_json::from_slice(&raw).map_err(|error| error.to_string())
}

pub(super) fn verify_installed_checksum(
    name: &str,
    bytes: &[u8],
    checksums: &BTreeMap<String, String>,
) -> Result<(), String> {
    let expected = checksums
        .get(name)
        .ok_or_else(|| format!("capability surface resource `{name}` has no installed checksum"))?;
    let actual = format!("{:x}", Sha256::digest(bytes));
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!(
            "capability surface resource `{name}` does not match its installed checksum"
        ));
    }
    Ok(())
}

/// Read every declared asset (listed in `manifest.resources`) that lives under
/// an allowed surface root. Missing or symlinked assets are validation errors.
///
/// `checksums` is `Some` for an installed pack (the payload hashes written by
/// the pack manager) and `None` while validating an uninstalled source tree at
/// packaging time, where `checksums.json` does not exist yet.
fn surface_inventory(
    root: &Path,
    manifest: &CapabilityPackManifest,
    surfaces: &[CapabilitySurface],
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let roots = surface_roots(surfaces);
    let mut files = BTreeMap::new();
    let mut total = 0usize;
    for resource in &manifest.resources {
        if resource.ends_with('/') {
            continue;
        }
        relative_path(resource)?;
        if !roots.iter().any(|root| under_root(resource, root)) {
            continue;
        }
        let path = inside(root, resource)?;
        let bytes = fs::read(&path).map_err(|error| error.to_string())?;
        if let Some(checksums) = checksums {
            verify_installed_checksum(resource, &bytes, checksums)?;
        }
        total = total.saturating_add(bytes.len());
        if total > MAX_SURFACE_ASSET_BYTES || files.len() >= MAX_SURFACE_ASSET_FILES {
            return Err("capability surface assets exceed limits".into());
        }
        files.insert(resource.clone(), bytes);
    }
    Ok(files)
}

fn surface_digest(
    root: &Path,
    manifest: &CapabilityPackManifest,
    surfaces: &[CapabilitySurface],
    checksums: Option<&BTreeMap<String, String>>,
) -> Result<String, String> {
    let declaration = inside(root, SURFACES_RESOURCE_PATH)?;
    let bytes = fs::read(&declaration).map_err(|error| error.to_string())?;
    let mut hash = Sha256::new();
    hash.update(b"tron-capability-surfaces-v1\0");
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(&bytes);
    let files = surface_inventory(root, manifest, surfaces, checksums)?;
    for (name, content) in &files {
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update((content.len() as u64).to_le_bytes());
        hash.update(content);
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// Mirror of the Tier 1 HTTP factory's call-name derivation used by Tron's
/// tool catalog, so `matchTools` ownership matches the runtime call name.
/// Delegates to the single implementation in `host_tool_catalog`.
pub(crate) fn http_declaration_call_name(
    declaration: &eliteforge_agent_capability_runtime::DeclarativeHttpToolDeclaration,
) -> String {
    super::host_tool_catalog::http_declaration_call_name(declaration)
}

/// `WasmToolProvider::model_call_name` mirror: `{packId}__{name}` when short
/// enough, otherwise a deterministic hashed suffix.
pub(crate) fn wasm_model_call_name(pack_id: &str, name: &str) -> String {
    let sanitized: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let direct = format!("{pack_id}__{sanitized}");
    if !sanitized.is_empty() && direct.len() <= 64 {
        return direct;
    }
    let digest = Sha256::digest(name.as_bytes());
    let short: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{pack_id}__t_{short}")
}

/// True when `name` is a tool identity owned by this capability pack. Used to
/// validate `matchTools` at declaration time (no runtime catalog needed).
fn surface_tool_name_owned(manifest: &CapabilityPackManifest, name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && SURFACE_TOOL_TIERS
            .iter()
            .any(|tier| tier.owns_declared_name(manifest, name))
}

fn validate_surface_permission(permission: &str) -> Result<String, String> {
    let permission = permission.trim();
    if permission.is_empty() {
        return Err("capability surface permission must not be empty".into());
    }
    if matches!(permission, "tools.call" | "backend.call" | "agent.read") {
        return Ok(permission.to_owned());
    }
    if permission.starts_with("host.") {
        eliteforge_agent_capability_runtime::validate_permission_entry(permission).map_err(
            |message| format!("invalid capability surface permission `{permission}`: {message}"),
        )?;
        return Ok(permission.to_owned());
    }
    Err(format!(
        "unsupported capability surface permission `{permission}`"
    ))
}

fn validate_surface(
    index: usize,
    surface: &CapabilitySurface,
    manifest: &CapabilityPackManifest,
    files: &BTreeMap<String, Vec<u8>>,
    ids: &mut BTreeSet<String>,
    has_native: &mut bool,
) -> Result<(), String> {
    let id = surface.id.as_str();
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(format!(
            "surface[{index}].id must match [A-Za-z0-9_-]{{1,64}}"
        ));
    }
    if !ids.insert(id.to_owned()) {
        return Err(format!("duplicate capability surface id: {id}"));
    }
    let spec = surface_slot_spec(&surface.slot).ok_or_else(|| {
        format!(
            "surface `{id}` declares unsupported slot `{}`",
            surface.slot
        )
    })?;
    for required in ["zh-CN", "en-US"] {
        if surface
            .title
            .get(required)
            .is_none_or(|value| value.trim().is_empty())
        {
            return Err(format!(
                "surface `{id}` title requires non-empty `{required}`"
            ));
        }
    }
    if let Some(icon) = surface.icon.as_deref()
        && (icon.trim().is_empty() || icon.len() > 128) {
            return Err(format!("surface `{id}` has an invalid icon name"));
        }
    match surface.mode.as_str() {
        "native" => {
            if surface.entry.is_some() {
                return Err(format!(
                    "surface `{id}`: `entry` is only valid for iframe surfaces"
                ));
            }
            *has_native = true;
        }
        "iframe" => {
            if !spec.allows_mode("iframe") {
                return Err(format!(
                    "surface `{id}`: iframe mode is only valid for the `page` slot"
                ));
            }
            let entry = surface
                .entry
                .as_deref()
                .ok_or_else(|| format!("surface `{id}`: iframe mode requires its own `entry`"))?;
            relative_path(entry)?;
            if !entry.starts_with("ui/") {
                return Err(format!("surface `{id}`: iframe entry must live under ui/"));
            }
            if !entry.ends_with(".html") {
                return Err(format!("surface `{id}`: iframe entry must be an HTML file"));
            }
            if !manifest.resources.iter().any(|resource| resource == entry) {
                return Err(format!(
                    "surface `{id}`: iframe entry `{entry}` must be listed in manifest.resources"
                ));
            }
            if !files.contains_key(entry) {
                return Err(format!(
                    "surface `{id}`: iframe entry `{entry}` is missing from surface assets"
                ));
            }
        }
        other => {
            return Err(format!(
                "surface `{id}` declares unsupported mode `{other}`"
            ));
        }
    }
    if surface.keep_alive && !spec.allows_field(SurfaceSlotField::KeepAlive) {
        return Err(format!(
            "surface `{id}`: keepAlive is not valid on the `{}` slot",
            spec.slot
        ));
    }
    if !surface.match_tools.is_empty() {
        if !spec.allows_field(SurfaceSlotField::MatchTools) {
            return Err(format!(
                "surface `{id}`: matchTools is not valid on the `{}` slot",
                spec.slot
            ));
        }
        for name in &surface.match_tools {
            if !surface_tool_name_owned(manifest, name) {
                return Err(format!(
                    "surface `{id}`: matchTools entry `{name}` is not a tool of this pack"
                ));
            }
        }
    }
    if !surface.message_roles.is_empty() {
        if !spec.allows_field(SurfaceSlotField::MessageRoles) {
            return Err(format!(
                "surface `{id}`: messageRoles is not valid on the `{}` slot",
                spec.slot
            ));
        }
        for role in &surface.message_roles {
            if !ALLOWED_MESSAGE_ROLES.contains(&role.as_str()) {
                return Err(format!("surface `{id}`: unsupported message role `{role}`"));
            }
        }
    }
    if !surface.scopes.is_empty() {
        if !spec.allows_field(SurfaceSlotField::Scopes) {
            return Err(format!(
                "surface `{id}`: scopes are not valid on the `{}` slot",
                spec.slot
            ));
        }
        for scope in &surface.scopes {
            if !spec.scopes.contains(&scope.as_str()) {
                return Err(format!("surface `{id}`: unsupported scope `{scope}`"));
            }
        }
    }
    if spec.allows_field(SurfaceSlotField::Placement) {
        if !spec.placements.contains(&surface.placement.as_str()) {
            return Err(format!(
                "surface `{id}`: unsupported placement `{}`",
                surface.placement
            ));
        }
    } else if surface.placement != default_surface_placement() {
        return Err(format!(
            "surface `{id}`: placement is not valid on the `{}` slot",
            spec.slot
        ));
    }
    Ok(())
}

fn parse_surfaces_root(
    root: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<Option<CapabilitySurfacesManifest>, String> {
    if !manifest
        .resources
        .iter()
        .any(|resource| resource == SURFACES_RESOURCE_PATH)
    {
        return Ok(None);
    }
    let file_path = inside(root, SURFACES_RESOURCE_PATH)?;
    let metadata = fs::metadata(&file_path).map_err(|error| error.to_string())?;
    if metadata.len() > MAX_SURFACES_FILE_BYTES {
        return Err("capability surfaces declaration exceeds 1 MiB".into());
    }
    let bytes = fs::read(&file_path).map_err(|error| error.to_string())?;
    let parsed: SurfacesFile = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid {SURFACES_RESOURCE_PATH}: {error}"))?;
    let declaration: CapabilitySurfacesManifest = parsed.into();
    if declaration.version != 1 {
        return Err("unsupported capability surfaces declaration version".into());
    }
    if declaration.surfaces.len() > MAX_SURFACES {
        return Err("capability surfaces exceed the maximum of 32".into());
    }
    Ok(Some(declaration))
}

fn validate_surfaces(
    _root: &Path,
    manifest: &CapabilityPackManifest,
    declaration: &mut CapabilitySurfacesManifest,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<(), String> {
    let mut ids = BTreeSet::new();
    let mut has_native = false;
    for (index, surface) in declaration.surfaces.iter().enumerate() {
        validate_surface(index, surface, manifest, files, &mut ids, &mut has_native)?;
    }
    if has_native {
        let entry = declaration
            .entry
            .as_deref()
            .ok_or("native capability surfaces require a top-level `entry`")?;
        relative_path(entry)?;
        if !entry.starts_with("ui/") {
            return Err("native capability surface entry must live under ui/".into());
        }
        if !entry.ends_with(".js") {
            return Err("native capability surface entry must be a single .js file".into());
        }
        if !manifest.resources.iter().any(|resource| resource == entry) {
            return Err(
                "native capability surface entry must be listed in manifest.resources".into(),
            );
        }
        let bytes = files
            .get(entry)
            .ok_or("native capability surface entry is missing")?;
        if bytes.len() as u64 > MAX_JS_BYTES {
            return Err("native capability surface entry exceeds 4 MiB".into());
        }
    } else if let Some(entry) = declaration.entry.as_deref() {
        // A declaration with only iframe pages may still carry a top-level
        // bundle for future native surfaces; validate it if present.
        relative_path(entry)?;
        if !entry.starts_with("ui/") || !entry.ends_with(".js") {
            return Err("capability surface entry must be a ui/*.js file".into());
        }
    }
    if let Some(style) = declaration.style.as_deref() {
        relative_path(style)?;
        if !style.starts_with("ui/") {
            return Err("capability surface style must live under ui/".into());
        }
        if !style.ends_with(".css") {
            return Err("capability surface style must be a .css file".into());
        }
        if !manifest.resources.iter().any(|resource| resource == style) {
            return Err("capability surface style must be listed in manifest.resources".into());
        }
        let bytes = files
            .get(style)
            .ok_or("capability surface style is missing")?;
        if bytes.len() as u64 > MAX_CSS_BYTES {
            return Err("capability surface style exceeds 1 MiB".into());
        }
    }
    let mut permissions = Vec::with_capacity(declaration.permissions.len());
    let mut seen = BTreeSet::new();
    for permission in &declaration.permissions {
        let permission = validate_surface_permission(permission)?;
        if !seen.insert(permission.clone()) {
            return Err(format!(
                "duplicate capability surface permission `{permission}`"
            ));
        }
        // The surface declaration may only narrow the package manifest; it
        // cannot claim a permission the package itself did not declare.
        if !manifest
            .permissions
            .iter()
            .any(|declared| declared.trim() == permission)
        {
            return Err(format!(
                "capability surface permission `{permission}` is not declared by manifest.permissions"
            ));
        }
        permissions.push(permission);
    }
    declaration.permissions = permissions;
    for surface in &declaration.surfaces {
        if surface.mode == "iframe" {
            let entry = surface.entry.as_deref().unwrap_or_default();
            validation::validate(files, entry).map_err(|error| {
                format!(
                    "capability surface `{}` iframe page is invalid: {error}",
                    surface.id
                )
            })?;
        }
    }
    Ok(())
}

/// Parse and validate one pack's `tron/surfaces.json`. Returns `None` when the
/// pack does not declare surfaces (no legacy fallback).
pub(crate) fn read_surfaces_manifest(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<Option<CapabilitySurfacesManifest>, String> {
    let root = crate::shared::path::canonicalize(path).map_err(|error| error.to_string())?;
    let Some(mut declaration) = parse_surfaces_root(&root, manifest)? else {
        return Ok(None);
    };
    let checksums = installed_checksums(&root)?;
    let files = surface_inventory(&root, manifest, &declaration.surfaces, Some(&checksums))?;
    validate_surfaces(&root, manifest, &mut declaration, &files)?;
    Ok(Some(declaration))
}

/// Public (crate) read API for navigation/content validation: returns every
/// declared, validated surface or an empty vector when no surfaces are declared.
pub(crate) fn read_surfaces(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<Vec<CapabilitySurface>, String> {
    Ok(read_surfaces_manifest(path, manifest)?
        .map(|declaration| declaration.surfaces)
        .unwrap_or_default())
}

/// Packaging-time counterpart of [`read_surfaces_manifest`]: validates an
/// uninstalled source tree, which has no `checksums.json` yet (the archive
/// writer generates it), so payload hashes are not checked here.
fn read_surfaces_source_manifest(
    root: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<Option<CapabilitySurfacesManifest>, String> {
    let Some(mut declaration) = parse_surfaces_root(root, manifest)? else {
        return Ok(None);
    };
    let files = surface_inventory(root, manifest, &declaration.surfaces, None)?;
    validate_surfaces(root, manifest, &mut declaration, &files)?;
    Ok(Some(declaration))
}

/// Summary of a capability pack directory that passed
/// [`validate_capability_pack_dir`].
#[derive(Clone, Debug)]
pub struct ValidatedCapabilityPack {
    pub id: String,
    pub version: String,
    pub surfaces: usize,
    pub agents: usize,
    pub avatars: usize,
    pub themes: usize,
    pub navigation_menus: usize,
}

/// Validate every file declared by the manifest (resources, page entries,
/// backend executables / wasm module, stdio MCP programs) exists inside the
/// pack, and every declared skill directory exists. Mirrors the archive
/// installer's declared-resource checks.
fn validate_declared_pack_files(
    root: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<(), String> {
    let mut declared: Vec<(String, &str)> = Vec::new();
    for resource in &manifest.resources {
        declared.push(("resource".to_owned(), resource.as_str()));
    }
    for page in &manifest.pages {
        declared.push(("page entry".to_owned(), page.entry.as_str()));
    }
    if let Some(backend) = manifest.backend.as_ref() {
        if let Some(executables) = backend.executables() {
            for (platform, executable) in executables {
                declared.push((
                    format!("backend executable ({platform})"),
                    executable.as_str(),
                ));
            }
        }
        if let Some(module) = backend.wasm_module() {
            declared.push(("wasm backend module".to_owned(), module));
            if !manifest.resources.iter().any(|resource| resource == module) {
                return Err(format!(
                    "wasm backend module `{module}` must be listed in manifest.resources"
                ));
            }
        }
    }
    for mcp in &manifest.mcp {
        if let eliteforge_agent_capability_runtime::McpDeclarationTransport::Stdio {
            program, ..
        } = &mcp.transport
        {
            declared.push(("MCP stdio program".to_owned(), program.as_str()));
        }
    }
    for (label, path) in declared {
        inside(root, path).map_err(|error| format!("{label} `{path}` is unavailable: {error}"))?;
    }
    for directory in &manifest.skills {
        inside_directory(root, directory)
            .map_err(|error| format!("skill directory `{directory}` is unavailable: {error}"))?;
    }
    Ok(())
}

/// Validate a capability pack directory with the same host-side rules used to
/// import an installed pack: manifest + declared files/resources, surfaces,
/// agents, navigation and surface assets.
///
/// This is the single source of truth for packaging-time validation (for
/// example `examples/package_pages.rs`). It reuses the exact runtime readers
/// (`read_surfaces_manifest`'s parse/validate rules, `host_agents`,
/// `host_navigation`), with one packaging-time difference: an uninstalled
/// source tree has no `checksums.json` yet, so payload hashes are not verified.
pub fn validate_capability_pack_dir(path: &Path) -> Result<ValidatedCapabilityPack, String> {
    let root = crate::shared::path::canonicalize(path)
        .map_err(|error| format!("capability pack directory is unavailable: {error}"))?;
    let manifest_path = inside(&root, "manifest.json")?;
    let bytes =
        fs::read(&manifest_path).map_err(|error| format!("cannot read manifest.json: {error}"))?;
    let manifest: CapabilityPackManifest = serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid manifest.json: {error}"))?;
    manifest.validate().map_err(|error| error.to_string())?;

    validate_declared_pack_files(&root, &manifest)?;

    let surfaces = read_surfaces_source_manifest(&root, &manifest)?
        .map(|declaration| declaration.surfaces)
        .unwrap_or_default();
    let agents = super::host_agents::read_agent_infos(&root, &manifest)?;
    let avatars = super::host_avatars::validate_avatars_source(&root, &manifest)?;
    let themes = super::host_themes::validate_themes_source(&root, &manifest)?;
    let navigation_menus =
        super::host_navigation::validate_navigation_source(&root, &manifest, &surfaces)?;

    Ok(ValidatedCapabilityPack {
        id: manifest.id,
        version: manifest.version.to_string(),
        surfaces: surfaces.len(),
        agents: agents.len(),
        avatars,
        themes,
        navigation_menus,
    })
}

pub(super) fn content_type(path: &str) -> Option<&'static str> {
    let extension = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "json" => "application/json",
        "html" => "text/html; charset=utf-8",
        _ => return None,
    })
}

impl FrameworkHost {
    /// Bind the process-wide capability surface grant service from app bootstrap.
    pub(crate) fn bind_surface_grants(
        &self,
        grants: crate::application::capability::CapabilitySurfaceGrantService,
    ) -> Result<(), String> {
        self.0
            .surface_grants
            .set(grants)
            .map_err(|_| "capability surface grants already bound".to_string())
    }

    /// Installed+active pack with the newest manifest version, or `None` when
    /// the pack is not active.
    fn surface_active_pack(
        &self,
        pack_id: &str,
    ) -> Result<Option<(PathBuf, CapabilityPackManifest)>, String> {
        if !self.is_pack_active(pack_id) {
            return Ok(None);
        }
        let manifests =
            super::super::capability_catalog::latest_installed_manifests(&self.0.pack_root)?;
        Ok(manifests
            .into_iter()
            .find(|(_, _, manifest)| manifest.id == pack_id)
            .map(|(_, path, manifest)| (path, manifest)))
    }

    /// Read and validate the pack's surface declaration (active packs only),
    /// memoized for the current runtime generation.
    pub(crate) fn surface_declaration(
        &self,
        pack_id: &str,
    ) -> Result<Option<CapabilitySurfacesManifest>, String> {
        if !self.is_pack_active(pack_id) {
            return Ok(None);
        }
        let generation = {
            let mut cache = self
                .0
                .surface_tool_pack_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            // Read the generation and re-check activity only after the cache
            // lock is held. A reload/disable between a pre-lock read and the
            // lock would otherwise reset the shared cache to an older
            // generation and publish a declaration for an inactive pack.
            let generation = self.runtime_generation();
            if cache.generation != generation {
                cache.generation = generation;
                cache.owners.clear();
                cache.declarations.clear();
            }
            if !self.is_pack_active(pack_id) {
                return Ok(None);
            }
            if let Some(cached) = cache.declarations.get(pack_id) {
                return Ok(cached.clone());
            }
            generation
        };
        let result = if !self.is_pack_active(pack_id) {
            Ok(None)
        } else {
            match self.surface_active_pack(pack_id)? {
                Some((path, manifest)) => read_surfaces_manifest(&path, &manifest),
                None => Ok(None),
            }
        };
        if let Ok(declaration) = &result {
            let mut cache = self
                .0
                .surface_tool_pack_cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if cache.generation == generation && self.is_pack_active(pack_id) {
                cache
                    .declarations
                    .insert(pack_id.to_owned(), declaration.clone());
            }
        }
        result
    }

    /// Catalog entries for every active pack that declares surfaces.
    pub(crate) fn surface_pack_entries(&self) -> Result<Vec<SurfacePackEntry>, String> {
        let manifests =
            super::super::capability_catalog::latest_installed_manifests(&self.0.pack_root)?;
        let mut entries = Vec::new();
        for (_, path, manifest) in manifests {
            if !self.is_pack_active(&manifest.id) {
                continue;
            }
            let declaration = match read_surfaces_manifest(&path, &manifest) {
                Ok(Some(declaration)) => declaration,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(pack_id = %manifest.id, %error, "capability surfaces are invalid; omitting pack from the surface catalog");
                    continue;
                }
            };
            let root = match crate::shared::path::canonicalize(&path) {
                Ok(root) => root,
                Err(error) => {
                    tracing::warn!(pack_id = %manifest.id, %error, "capability pack root is unavailable; omitting pack from the surface catalog");
                    continue;
                }
            };
            let digest = match installed_checksums(&root).and_then(|checksums| {
                surface_digest(&root, &manifest, &declaration.surfaces, Some(&checksums))
            }) {
                Ok(digest) => digest,
                Err(error) => {
                    tracing::warn!(pack_id = %manifest.id, %error, "capability surface digest failed; omitting pack from the surface catalog");
                    continue;
                }
            };
            let agents = match super::host_agents::read_agent_infos(&path, &manifest) {
                Ok(agents) => agents,
                Err(error) => {
                    tracing::warn!(pack_id = %manifest.id, %error, "capability pack agents are invalid; omitting them from the surface catalog");
                    Vec::new()
                }
            };
            entries.push(SurfacePackEntry {
                pack_id: manifest.id.clone(),
                name: manifest.name.clone(),
                version: manifest.version.to_string(),
                digest,
                entry: declaration.entry.clone(),
                style: declaration.style.clone(),
                surfaces: declaration.surfaces,
                permissions: declaration.permissions,
                agents,
            });
        }
        Ok(entries)
    }

    /// Resolve one declared surface asset for the `/ui/{*asset}` route. Any
    /// inactive, undeclared, traversal or unsupported request is `None` (404).
    pub(crate) fn surface_asset(
        &self,
        pack_id: &str,
        asset: &str,
    ) -> Result<Option<SurfaceAsset>, String> {
        let Some((path, manifest)) = self.surface_active_pack(pack_id)? else {
            return Ok(None);
        };
        let root = crate::shared::path::canonicalize(&path).map_err(|e| e.to_string())?;
        // Parse only the declaration: `read_surfaces_manifest` validates the
        // whole asset inventory, which would load up to 16 MiB per request just
        // to serve one file. The target file alone is read below and must
        // match its installed SHA-256 checksum.
        let Some(declaration) = parse_surfaces_root(&root, &manifest)? else {
            return Ok(None);
        };
        if relative_path(asset).is_err() {
            return Ok(None);
        }
        let roots = surface_roots(&declaration.surfaces);
        if !roots.iter().any(|root| under_root(asset, root)) {
            return Ok(None);
        }
        if !manifest.resources.iter().any(|resource| resource == asset) {
            return Ok(None);
        }
        let Some(content_type) = content_type(asset) else {
            return Ok(None);
        };
        let file = inside(&root, asset)?;
        let metadata = fs::metadata(&file).map_err(|error| error.to_string())?;
        if metadata.len() as usize > MAX_SURFACE_ASSET_BYTES {
            return Err("capability surface asset exceeds the size limit".into());
        }
        let bytes = fs::read(&file).map_err(|error| error.to_string())?;
        let checksums = installed_checksums(&root)?;
        verify_installed_checksum(asset, &bytes, &checksums)?;
        Ok(Some(SurfaceAsset {
            path: asset.to_owned(),
            content_type,
            bytes,
        }))
    }

    /// Build the iframe page bundle for one `mode: "iframe"` surface.
    pub(crate) fn surface_iframe_bundle(
        &self,
        pack_id: &str,
        surface_id: &str,
    ) -> Result<Option<SurfaceIframeBundle>, String> {
        let Some((path, manifest)) = self.surface_active_pack(pack_id)? else {
            return Ok(None);
        };
        let root = crate::shared::path::canonicalize(&path).map_err(|e| e.to_string())?;
        let Some(declaration) = read_surfaces_manifest(&path, &manifest)? else {
            return Ok(None);
        };
        let Some(surface) = declaration
            .surfaces
            .iter()
            .find(|surface| surface.id == surface_id && surface.is_page() && surface.is_iframe())
        else {
            return Ok(None);
        };
        let Some(entry) = surface.entry.clone() else {
            return Ok(None);
        };
        let prefix = entry
            .rfind('/')
            .map(|index| entry[..=index].to_owned())
            .unwrap_or_default();
        let checksums = installed_checksums(&root)?;
        let files = surface_inventory(&root, &manifest, &declaration.surfaces, Some(&checksums))?;
        let digest = surface_digest(&root, &manifest, &declaration.surfaces, Some(&checksums))?;
        let mut assets = BTreeMap::new();
        for (name, bytes) in files {
            if under_root(&name, &prefix) {
                assets.insert(
                    name,
                    base64::engine::general_purpose::STANDARD.encode(bytes),
                );
            }
        }
        Ok(Some(SurfaceIframeBundle {
            pack_id: pack_id.to_owned(),
            version: manifest.version.to_string(),
            digest,
            surface_id: surface.id.clone(),
            title: surface.title.clone(),
            entry,
            assets,
        }))
    }

    /// True when a manifest declares a runtime tool identity belonging to itself.
    fn surface_manifest_owns_tool(
        manifest: &CapabilityPackManifest,
        tool_id: &str,
        call_name: &str,
        mcp_owner: Option<&str>,
    ) -> bool {
        SURFACE_TOOL_TIERS
            .iter()
            .any(|tier| tier.owns_runtime_tool(manifest, tool_id, call_name, mcp_owner))
    }

    /// Which active capability pack owns a runtime tool descriptor. Built-in
    /// harness packs are excluded (only external capability packs emit events).
    pub(crate) fn surface_tool_pack(&self, tool_id: &str, call_name: &str) -> Option<String> {
        if let Some(resources) = self.0.capability_resources.get() {
            // Hot path: the ownership row is a direct keyed lookup. Do not
            // clone the whole resource table just to find one tool.
            for code in [tool_id, call_name] {
                if let Ok(Some(owner)) = resources.resource(CapabilityResourceKind::Tool, code) {
                    // A built-in pack/tool row is authoritative: it must not
                    // fall through to scanning installed manifests. An inactive
                    // owner no longer owns anything.
                    return (self.is_pack_active(&owner.pack_id)
                        && !Self::builtin_pack(&owner.pack_id))
                    .then_some(owner.pack_id);
                }
            }
        }
        let mut cache = self
            .0
            .surface_tool_pack_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Read the generation only after the lock is held so a concurrent
        // reload cannot roll the shared cache back to an older generation.
        let generation = self.runtime_generation();
        if cache.generation != generation {
            cache.generation = generation;
            cache.owners.clear();
            cache.declarations.clear();
        }
        let key = (tool_id.to_owned(), call_name.to_owned());
        // Platform MCP servers are settings rows: adding, removing or renaming
        // one does not advance `runtime_generation`, so MCP longest-prefix
        // attribution is never memoized across calls. Every other tool identity
        // is fully described by installed manifests, which the generation
        // tracks.
        let cacheable =
            !surface_mcp_sensitive_name(tool_id) && !surface_mcp_sensitive_name(call_name);
        if cacheable
            && let Some(cached) = cache.owners.get(&key) {
                return cached.clone();
            }
        let owner =
            match super::super::capability_catalog::latest_installed_manifests(&self.0.pack_root) {
                Ok(manifests) => {
                    // Longest-prefix resolution over every runtime MCP server
                    // name that could have produced this tool name (pack
                    // manifests and platform MCP servers alike).
                    let mut known_servers = BTreeSet::new();
                    for (_, _, manifest) in &manifests {
                        for declaration in &manifest.mcp {
                            known_servers.insert(declaration.id.clone());
                        }
                    }
                    if let Some(mcp) = self.0.mcp.get()
                        && let Ok(servers) = mcp.list_platform_servers(
                            crate::domain::mcp::PlatformMcpServerListQuery {
                                search: None,
                                status: None,
                            },
                        ) {
                            for server in servers {
                                known_servers.insert(server.server_code);
                            }
                        }
                    let mcp_owner = longest_mcp_server_for_tool(call_name, &known_servers)
                        .or_else(|| longest_mcp_server_for_tool(tool_id, &known_servers));
                    manifests.into_iter().find_map(|(_, _, manifest)| {
                        if Self::builtin_pack(&manifest.id) || !self.is_pack_active(&manifest.id) {
                            return None;
                        }
                        Self::surface_manifest_owns_tool(
                            &manifest,
                            tool_id,
                            call_name,
                            mcp_owner.as_deref(),
                        )
                        .then_some(manifest.id)
                    })
                }
                Err(_) => None,
            };
        if cacheable {
            cache.owners.insert(key, owner.clone());
        }
        owner
    }

    async fn surface_services(
        &self,
    ) -> Result<eliteforge_agent_plugin_core::ServiceRegistry, String> {
        let framework = self.framework().await.map_err(|error| error.to_string())?;
        framework.services().map_err(|error| error.to_string())
    }

    /// Catalog of pack-owned tools for the surface tools endpoint. Tiers are
    /// consulted in registry order and deduplicated by call name.
    pub(crate) async fn surface_tools(
        &self,
        pack_id: &str,
        locale: &str,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
    ) -> Result<Vec<SurfaceToolInfo>, String> {
        let Some((_, manifest)) = self.surface_active_pack(pack_id)? else {
            return Err("capability pack is unavailable".into());
        };
        let services = self.surface_services().await.ok();
        let context = SurfaceToolContext {
            host: self,
            pack_id,
            manifest: &manifest,
            locale,
            user_code,
            workspace_code,
            services: services.as_ref(),
        };
        let mut tools = Vec::new();
        let mut seen = BTreeSet::new();
        for tier in SURFACE_TOOL_TIERS {
            for info in tier.list_tools(&context).await {
                if seen.insert(info.call_name.clone()) {
                    tools.push(info);
                }
            }
        }
        Ok(tools)
    }

    /// Direct invocation of a pack-owned tool. `NotOwned` means the name is
    /// not a tool of this pack; other variants classify execution failures so
    /// the HTTP layer can localize them and preserve indeterminate outcomes.
    ///
    /// Tiers are consulted in registry order; the first tier that owns the name
    /// performs authorization, argument validation and execution.
    pub(crate) async fn surface_invoke(
        &self,
        pack_id: &str,
        requested: &str,
        arguments: serde_json::Value,
        locale: &str,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
    ) -> Result<SurfaceToolExecution, SurfaceToolError> {
        let requested = requested.trim();
        if requested.is_empty() {
            return Err(SurfaceToolError::NotOwned);
        }
        let Some((_, manifest)) = self
            .surface_active_pack(pack_id)
            .map_err(SurfaceToolError::Failed)?
        else {
            return Err(SurfaceToolError::NotOwned);
        };
        let services = self
            .surface_services()
            .await
            .map_err(SurfaceToolError::Failed)?;
        let (options, run) = self
            .surface_run_context(locale, user_code, workspace_code)
            .map_err(SurfaceToolError::Failed)?;
        let _options = options;
        let context = SurfaceToolContext {
            host: self,
            pack_id,
            manifest: &manifest,
            locale,
            user_code,
            workspace_code,
            services: Some(&services),
        };
        let invocation = SurfaceToolInvocation {
            context: &context,
            requested,
            arguments: &arguments,
            run: &run,
        };
        for tier in SURFACE_TOOL_TIERS {
            if let Some(execution) = tier.invoke_tool(&invocation).await? {
                return Ok(execution);
            }
        }
        Err(SurfaceToolError::NotOwned)
    }

    /// Build the framework run context for a direct surface invocation and
    /// inject the scoped external-account broker and variable provider. Tron
    /// agent runs get both from `HostExecution`; surface calls have no run
    /// snapshot, so the provider is constructed for an explicit workspace
    /// scope (empty = platform scope) and no longer requires `HostExecution`.
    fn surface_run_context(
        &self,
        locale: &str,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
    ) -> Result<(fw::ModelInvocationOptions, fw::RunContext), String> {
        let options = fw::ModelInvocationOptions::for_call(&fw::RunLimits::default())
            .map_err(|error| error.to_string())?;
        let mut run = options
            .run
            .clone()
            .ok_or_else(|| "capability run context is unavailable".to_string())?;
        run.locale = Some(locale.to_owned());
        run.session_id = "capability-surface".into();
        // The host bridge forwards the workspace already selected and
        // validated for the request (the HTTP layer rejects unknown or
        // inactive workspace codes). An absent workspace stays platform-scoped.
        let workspace = workspace_code.unwrap_or("");
        if let Some(variables) = self.0.variables.get() {
            let provider = super::super::http_variables::TronHttpVariableProvider::for_workspace(
                variables.clone(),
                workspace,
            );
            run.extensions.insert(Arc::new(provider)
                as Arc<dyn eliteforge_agent_capability_runtime::HttpVariableProvider>);
        }
        // OAuth token acquisition for `http_tools` and WASM `host.http` needs
        // the run-scoped broker, exactly like agent runs. Without a request
        // user the broker denies; the local profile always provides one.
        if let Some(service) = self.external_accounts() {
            let broker = crate::application::external_account::HostExternalAccountBroker::new(
                service,
                user_code.map(str::to_owned),
                workspace,
            );
            run.extensions.insert(broker.arc());
        }
        Ok((options, run))
    }

    /// Enforce the platform tool permission gate for a direct surface call.
    /// The GUI path must not bypass what a model tool invocation would face.
    fn surface_authorize_tool(&self, call_name: &str) -> Result<(), SurfaceToolError> {
        let Some(management) = self.0.agent_management.get() else {
            return Ok(());
        };
        match management.platform_tool_allowed(call_name) {
            Ok(true) => Ok(()),
            Ok(false) => Err(SurfaceToolError::ToolNotAllowed),
            Err(error) => Err(SurfaceToolError::Failed(format!("{error:?}"))),
        }
    }

    /// Forward `backend-call` to a persistent Tier 3 sidecar `PageSession`.
    /// `Ok(None)` means this pack has no live Tier 3 native instance (or does
    /// not declare surfaces). The page descriptor is built from
    /// `tron/surfaces.json` (`page` surface first, then any native surface,
    /// then the first declared surface), so `manifest.pages` is not required.
    pub(crate) async fn surface_backend_call(
        &self,
        pack_id: &str,
        method: &str,
        params: serde_json::Value,
        locale: &str,
    ) -> Result<Option<serde_json::Value>, String> {
        let Some((path, manifest)) = self.surface_active_pack(pack_id)? else {
            return Ok(None);
        };
        // Tier 3 sidecars are the native backend runtime; WASM packs have no
        // page peer that could receive `page.call`.
        if !manifest.backend.as_ref().is_some_and(|backend| {
            backend.kind() == eliteforge_agent_capability_runtime::BackendKind::Native
        }) {
            return Ok(None);
        }
        let Some(declaration) = read_surfaces_manifest(&path, &manifest)? else {
            return Ok(None);
        };
        if sidecar_surface_descriptor(pack_id, &declaration, &manifest, locale).is_none() {
            return Ok(None);
        }
        let Ok(services) = self.surface_services().await else {
            return Ok(None);
        };
        let directory =
            eliteforge_agent_capability_runtime::CapabilityInstanceDirectory::from_services(
                &services,
            );
        let Some(instance) = directory.find_by_pack_id(pack_id) else {
            return Ok(None);
        };
        let session = self
            .surface_sidecar_session(pack_id, &declaration, &manifest, instance.clone(), locale)
            .await?;
        session
            .call(session.id(), &instance.identity, method, params)
            .await
            .map(Some)
            .map_err(|error| error.to_string())
    }
}

/// One persistent Tier 3 sidecar `PageSession` cached for an active pack.
/// `generation` ties it to the runtime assembly that created it: reload /
/// disable / uninstall bump `runtime_generation` and call
/// [`FrameworkHost::close_surface_sidecar_sessions`].
pub(crate) struct SidecarPageSession {
    pub(crate) generation: u64,
    pub(crate) session: Arc<eliteforge_agent_capability_runtime::PageSession>,
}

impl FrameworkHost {
    /// Close and drop every cached Tier 3 sidecar `PageSession`. Called before
    /// the capability runtime assembly is replaced so page leases are released
    /// on reload / disable / uninstall and implementation toggles.
    pub(crate) async fn close_surface_sidecar_sessions(&self) {
        let sessions = {
            let mut cached = self.0.surface_sidecar_sessions.lock().await;
            std::mem::take(&mut *cached)
        };
        for (_, cached) in sessions {
            cached.session.close();
        }
    }

    /// Return the cached sidecar session for `pack_id`, creating it (and its
    /// `PageMessage` -> `PackEventHub` forwarder) when absent or stale.
    async fn surface_sidecar_session(
        &self,
        pack_id: &str,
        declaration: &CapabilitySurfacesManifest,
        manifest: &CapabilityPackManifest,
        instance: Arc<eliteforge_agent_capability_runtime::BackendInstance>,
        locale: &str,
    ) -> Result<Arc<eliteforge_agent_capability_runtime::PageSession>, String> {
        let mut cached = self.0.surface_sidecar_sessions.lock().await;
        // Read the generation and re-check activity only after taking the
        // sidecar lock: a reload/disable in between would otherwise let this
        // call insert a session tagged with the previous generation.
        let generation = self.runtime_generation();
        if !self.is_pack_active(pack_id) {
            return Err("capability pack is not active".into());
        }
        if let Some(existing) = cached.get(pack_id)
            && existing.generation == generation {
                return Ok(existing.session.clone());
            }
        if let Some(previous) = cached.remove(pack_id) {
            previous.session.close();
        }
        let descriptor = sidecar_surface_descriptor(pack_id, declaration, manifest, locale)
            .ok_or_else(|| "capability pack declares no surface for its sidecar".to_string())?;
        let context = eliteforge_agent_capability_runtime::PageContext {
            theme: "light".into(),
            language: locale.to_owned(),
            data: serde_json::json!({}),
        };
        let (session, mut receiver) =
            eliteforge_agent_capability_runtime::PageSession::new_for_pack(
                instance,
                descriptor,
                context,
                BTreeSet::new(),
                Arc::new(eliteforge_agent_capability_runtime::NoPageHost),
            )
            .map_err(|error| error.to_string())?;
        // Re-check before spawning the forwarder and publishing the session:
        // the pack may have been disabled or the runtime replaced while the
        // sidecar session was being constructed.
        if !self.is_pack_active(pack_id) || self.runtime_generation() != generation {
            session.close();
            return Err("capability pack is no longer active".into());
        }
        // Forward every `PageMessage` published by the sidecar to this pack's
        // SSE subscribers for the lifetime of the cached session.
        let hub = self.pack_event_hub();
        let event_pack = pack_id.to_owned();
        tokio::spawn(async move {
            while let Some(message) = receiver.recv().await {
                hub.publish_custom(&event_pack, &message.topic, message.data);
            }
        });
        cached.insert(
            pack_id.to_owned(),
            SidecarPageSession {
                generation,
                session: session.clone(),
            },
        );
        Ok(session)
    }
}

/// Build the Tier 3 sidecar page descriptor from `tron/surfaces.json`.
/// Prefer the pack's `page` surface (the primary view), then any native
/// surface, then the first declared surface. Legacy `manifest.pages` entries
/// are used as a fallback when the surfaces declaration has no matching page
/// surface, so sidecar-only and mixed legacy packs keep working; declaring
/// `manifest.pages` is never required.
fn sidecar_surface_descriptor(
    pack_id: &str,
    declaration: &CapabilitySurfacesManifest,
    manifest: &CapabilityPackManifest,
    locale: &str,
) -> Option<eliteforge_agent_capability_runtime::PageDescriptor> {
    let surface = declaration
        .surfaces
        .iter()
        .find(|surface| surface.is_page())
        .or_else(|| {
            declaration
                .surfaces
                .iter()
                .find(|surface| surface.mode == "native")
        })
        .or_else(|| declaration.surfaces.first());
    if let Some(surface) = surface {
        let legacy = manifest.pages.iter().find(|page| page.id == surface.id);
        // A pack that still declares framework `manifest.pages` is validated
        // by the backend SDK against those page ids, so only use the surfaces
        // descriptor when it matches a declared page (or when `manifest.pages`
        // is absent altogether, which is the new surfaces-only pack shape).
        if legacy.is_some() || manifest.pages.is_empty() {
            return Some(eliteforge_agent_capability_runtime::PageDescriptor {
                id: surface.id.clone(),
                title: surface.title_for(locale),
                plugin: pack_id.to_owned(),
                entry: surface
                    .entry
                    .clone()
                    .or_else(|| legacy.map(|page| page.entry.clone()))
                    .or_else(|| declaration.entry.clone())
                    .unwrap_or_default(),
                permissions: declaration.permissions.clone(),
                topics: Vec::new(),
            });
        }
    }
    let page = manifest.pages.first()?;
    Some(eliteforge_agent_capability_runtime::PageDescriptor {
        id: page.id.clone(),
        title: page.title.clone(),
        plugin: page.plugin.clone(),
        entry: page.entry.clone(),
        permissions: page.permissions.clone(),
        topics: page.topics.clone(),
    })
}

fn sanitize_tool_segment(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

/// Failure class of a direct capability-surface tool invocation. The HTTP
/// layer maps each variant to a localized protocol error; detail strings are
/// only logged server-side and never concatenated onto the response message.
#[derive(Debug)]
pub(crate) enum SurfaceToolError {
    /// The requested tool is not declared/owned by this capability pack.
    NotOwned,
    /// Platform tool permission currently forbids this tool.
    ToolNotAllowed,
    /// Arguments do not match the tool's declared input schema.
    InvalidArguments(String),
    /// Side effects may have happened but the outcome is unknown (timeout,
    /// trap, cancellation). Callers must not retry blindly.
    Indeterminate(String),
    /// Internal execution failure (detail only for logs).
    Failed(String),
}

fn surface_tool_error(error: fw::ToolError) -> SurfaceToolError {
    match error {
        fw::ToolError::Indeterminate(detail) => SurfaceToolError::Indeterminate(detail),
        fw::ToolError::Failed(detail) => SurfaceToolError::Failed(detail),
    }
}

/// Validate direct surface-tool arguments against the same `input_schema` the
/// agent loop enforces. Validation failures are returned without echoing
/// internal schema/diagnostic text to the caller.
fn surface_validate_arguments(
    schema: &serde_json::Value,
    arguments: &serde_json::Value,
) -> Result<(), SurfaceToolError> {
    let validator = fw::compile_schema(schema).map_err(|error| {
        SurfaceToolError::Failed(format!("capability tool input schema is invalid: {error}"))
    })?;
    let errors = validator
        .iter_errors(arguments)
        .take(8)
        .map(|error| error.to_string())
        .collect::<Vec<_>>();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(SurfaceToolError::InvalidArguments(errors.join("; ")))
    }
}

/// Pick the longest known MCP server id whose `mcp_<server>_` prefix matches a
/// runtime MCP tool name. Ties between distinct servers are ambiguous and
/// yield `None` (do not attribute the tool to any pack).
fn longest_mcp_server_for_tool(name: &str, servers: &BTreeSet<String>) -> Option<String> {
    let base = name.trim().strip_prefix("tron.").unwrap_or(name.trim());
    if !base.starts_with("mcp_") {
        return None;
    }
    let mut best: Option<(usize, Option<&String>)> = None;
    for server in servers {
        let prefix = format!("mcp_{}_", sanitize_tool_segment(server));
        let Some(rest) = base.strip_prefix(&prefix) else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        match best {
            None => best = Some((prefix.len(), Some(server))),
            Some((length, _)) if prefix.len() > length => best = Some((prefix.len(), Some(server))),
            Some((length, current)) if prefix.len() == length
                && current.is_some_and(|existing| existing != server) => {
                    best = Some((length, None));
                }
            _ => {}
        }
    }
    best.and_then(|(_, owner)| owner.cloned())
}

fn surface_mcp_server_codes(manifest: &CapabilityPackManifest) -> Vec<String> {
    let mut codes: Vec<String> = manifest
        .mcp
        .iter()
        .map(|declaration| declaration.id.clone())
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

/// True when `name` may be an MCP runtime tool name. MCP ownership is derived
/// from the live platform MCP server list (so the longest prefix can change
/// without advancing `runtime_generation`) and must therefore never be
/// memoized in [`ToolPackCache`].
fn surface_mcp_sensitive_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed
        .strip_prefix("tron.")
        .unwrap_or(trimmed)
        .starts_with("mcp_")
}

fn surface_provider_owned_by_pack(manifest: &CapabilityPackManifest, plugin_id: &str) -> bool {
    manifest
        .http_tools
        .iter()
        .any(|declaration| declaration.id == plugin_id)
        || manifest
            .mcp
            .iter()
            .any(|declaration| declaration.id == plugin_id)
        || manifest.implementations.iter().any(|implementation| {
            implementation.id == plugin_id && implementation.extension == "framework.tool-provider"
        })
        || manifest.plugins.iter().any(|plugin| plugin == plugin_id)
}

/// Normalize a framework `ToolOutput` for the surface invoke DTO: the
/// structured JSON payload when present, otherwise the text content.
fn surface_tool_output_value(output: &fw::ToolOutput) -> serde_json::Value {
    if let Some(structured) = output.structured.clone() {
        return structured;
    }
    let text = output
        .content
        .0
        .iter()
        .filter_map(|block| match block {
            fw::ContentBlock::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    if !text.is_empty() {
        return serde_json::Value::String(text);
    }
    serde_json::to_value(&output.content).unwrap_or(serde_json::Value::Null)
}

/// In-memory tool→pack ownership index, valid for one runtime generation.
/// The event middleware runs after every tool completion; without this cache
/// it would re-read every installed `manifest.json` from disk on each call.
/// MCP-sensitive tool names are deliberately never memoized here: platform MCP
/// servers can change without advancing the runtime generation (see
/// `surface_tool_pack`).
#[derive(Default)]
pub(crate) struct ToolPackCache {
    generation: u64,
    owners: std::collections::HashMap<(String, String), Option<String>>,
    /// Validated surface declarations per active pack, valid for one runtime
    /// generation. The capability request guard consults this on every
    /// capability-originated request; without it every request would re-read
    /// all UI assets while validating the declaration.
    declarations: std::collections::HashMap<String, Option<CapabilitySurfacesManifest>>,
}
