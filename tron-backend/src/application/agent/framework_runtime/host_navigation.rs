//! Bridge product navigation resources into package lifecycle operations.
use super::host_surfaces::{
    CapabilitySurface, SurfaceNavigationTarget, surface_matches_navigation,
};
use super::*;
use crate::application::navigation::packs::{NavigationContribution, RESOURCE_PATH};
use eliteforge_agent_capability_runtime::CapabilityPackManifest;

/// Maximum navigation tree depth used when a pack is validated in isolation at
/// packaging time. The runtime `NavigationService` applies its configured
/// `navigation.max_depth` (default 16) when syncing a contribution.
const MAX_NAVIGATION_DEPTH: usize = 16;

/// Read and structurally validate the pack's optional `tron/navigation.json`.
fn read_navigation_contribution(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<Option<NavigationContribution>, String> {
    if !manifest.resources.iter().any(|r| r == RESOURCE_PATH) {
        return Ok(None);
    }
    let root = crate::shared::path::canonicalize(path).map_err(|e| e.to_string())?;
    let file =
        crate::shared::path::canonicalize(path.join(RESOURCE_PATH)).map_err(|e| e.to_string())?;
    if !file.starts_with(&root) {
        return Err("navigation resource escapes capability package".into());
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(file)
        .map_err(|e| e.to_string())?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 1024 * 1024 {
        return Err("navigation resource exceeds 1 MiB".into());
    }
    let navigation: NavigationContribution =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid {RESOURCE_PATH}: {e}"))?;
    navigation
        .validate(MAX_NAVIGATION_DEPTH)
        .map_err(|e| format!("invalid {RESOURCE_PATH}: {e}"))?;
    Ok(Some(navigation))
}

/// Validate navigation menu targets against the pack's declared surfaces and
/// rewrite them into their namespaced host form.
///
/// Slot classification comes from `host_surfaces::SURFACE_SLOT_SPECS`: a
/// `PackPage` must target a `page` slot surface and a `Widget` must target a
/// `sidebar.widget` surface of the declaring pack.
fn apply_navigation_targets(
    manifest: &CapabilityPackManifest,
    surfaces: &[CapabilitySurface],
    navigation: &mut NavigationContribution,
) -> Result<(), String> {
    for menu in &mut navigation.menus {
        match menu.menu_type.as_str() {
            "PackPage" => {
                let id = menu.page_code.as_deref().ok_or("pageCode is required")?;
                if !surfaces.iter().any(|surface| {
                    surface.id == id
                        && surface_matches_navigation(surface, SurfaceNavigationTarget::PackPage)
                }) {
                    return Err(format!("unknown capability page `{id}`"));
                }
                menu.page_code = Some(format!("{}/{}", manifest.id, id));
            }
            "Widget" => {
                // Every pack-contributed Widget must explicitly target the
                // declaring pack's own `sidebar.widget` surface. Built-in host
                // widgets (`chat.projects`, ...) are never valid here: a pack
                // must not be able to forge a host widget entry.
                let code = menu
                    .page_code
                    .as_deref()
                    .ok_or("widget pageCode is required")?;
                let (declared_pack, surface_id) =
                    crate::domain::navigation::parse_pack_widget_code(code).ok_or_else(|| {
                        format!(
                            "widget `{}` must reference a capability pack surface (`pack:<packId>/<surfaceId>`)",
                            menu.code
                        )
                    })?;
                // Widget targets are always rewritten to the declaring pack prefix;
                // a pack can never point its navigation at another pack's surface.
                if declared_pack != manifest.id {
                    return Err(format!(
                        "widget `{}` references another capability pack",
                        menu.code
                    ));
                }
                if !surfaces.iter().any(|surface| {
                    surface.id == surface_id
                        && surface_matches_navigation(surface, SurfaceNavigationTarget::Widget)
                }) {
                    return Err(format!("unknown capability widget surface `{surface_id}`"));
                }
                menu.page_code = Some(format!("pack:{}/{}", manifest.id, surface_id));
            }
            // Built-in host pages are not part of an external pack's navigation
            // contribution: a pack cannot add or impersonate a host page.
            "Internal" => {
                return Err(format!(
                    "capability pack cannot contribute built-in page menu `{}`",
                    menu.code
                ));
            }
            // Only group labels and external links remain; their targets are
            // validated by `NavigationContribution::validate`.
            "Group" | "ExternalLink" => {}
            other => {
                return Err(format!(
                    "unsupported menu type `{other}` for capability pack menu `{}`",
                    menu.code
                ));
            }
        }
    }
    Ok(())
}

pub(crate) fn read_navigation(
    path: &Path,
    manifest: &CapabilityPackManifest,
) -> Result<NavigationContribution, String> {
    // Validate the surface declaration even when the pack contributes no
    // navigation, then validate page/widget targets against its slots.
    let surfaces = super::host_surfaces::read_surfaces(path, manifest)?;
    let Some(mut navigation) = read_navigation_contribution(path, manifest)? else {
        return Ok(NavigationContribution {
            version: 1,
            ..Default::default()
        });
    };
    apply_navigation_targets(manifest, &surfaces, &mut navigation)?;
    Ok(navigation)
}

/// Packaging-time navigation validation used by
/// `host_surfaces::validate_capability_pack_dir`: `surfaces` were parsed from
/// the uninstalled source tree, so no installed `checksums.json` is involved.
pub(crate) fn validate_navigation_source(
    path: &Path,
    manifest: &CapabilityPackManifest,
    surfaces: &[CapabilitySurface],
) -> Result<usize, String> {
    let Some(mut navigation) = read_navigation_contribution(path, manifest)? else {
        return Ok(0);
    };
    apply_navigation_targets(manifest, surfaces, &mut navigation)?;
    Ok(navigation.menus.len())
}
impl FrameworkHost {
    /// A `PACK_PAGE` origin may name any surface declared by an active pack.
    ///
    /// Sessions can be started from every host slot (page, right panel tab,
    /// floating overlay, ...), so the origin is validated against the pack's
    /// full declared surface list rather than only the routed-page slot.
    pub fn validate_capability_pack_page(
        &self,
        pack_id: &str,
        surface_id: &str,
    ) -> Result<(), String> {
        let declaration = self
            .surface_declaration(pack_id)?
            .ok_or_else(|| format!("capability pack `{pack_id}` has no active surfaces"))?;
        if declaration
            .surfaces
            .iter()
            .any(|surface| surface.id == surface_id)
        {
            Ok(())
        } else {
            Err(format!(
                "unknown capability surface `{surface_id}` for pack `{pack_id}`"
            ))
        }
    }

    /// True when the active pack declares `host.chat.run` in
    /// `tron/surfaces.json.permissions` and the user has granted it.
    ///
    /// Creating a `PACK_PAGE` session (and therefore talking to the pack's
    /// agent through chat) requires both the manifest declaration and an
    /// explicit host permission grant. A missing grant service fails closed.
    pub fn capability_pack_chat_run_granted(&self, pack_id: &str) -> Result<bool, String> {
        let Some(declaration) = self.surface_declaration(pack_id)? else {
            return Ok(false);
        };
        if !declaration.permissions.iter().any(|permission| {
            permission == crate::application::capability::route_permissions::HOST_CHAT_RUN
        }) {
            return Ok(false);
        }
        let Some(grants) = self.0.surface_grants.get() else {
            return Ok(false);
        };
        grants.is_granted(
            pack_id,
            crate::application::capability::route_permissions::HOST_CHAT_RUN,
        )
    }

    pub fn bind_navigation(
        &self,
        navigation: crate::application::navigation::NavigationService,
    ) -> Result<(), String> {
        self.0
            .navigation
            .set(navigation)
            .map_err(|_| "navigation already bound")?;
        self.sync_navigation_packs()
    }
    pub(super) fn sync_navigation_packs(&self) -> Result<(), String> {
        let Some(navigation) = self.0.navigation.get() else {
            return Ok(());
        };
        let manager =
            eliteforge_agent_capability_runtime::CapabilityPackManager::new(&self.0.pack_root)
                .map_err(|e| e.to_string())?;
        let mut selected = BTreeMap::new();
        for pack in manager.installed().map_err(|e| e.to_string())? {
            let slot = selected
                .entry(pack.manifest.id.clone())
                .or_insert_with(|| pack.clone());
            if pack.manifest.version > slot.manifest.version {
                *slot = pack;
            }
        }
        for (id, pack) in selected {
            let manifest = read_navigation(&pack.path, &pack.manifest)?;
            navigation.sync_pack(&id, &manifest, self.is_pack_active(&id))?;
        }
        Ok(())
    }
}
