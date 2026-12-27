use serde::Serialize;

#[path = "capability_skill_contents.rs"]
mod skills;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityContentInfo {
    pub kind: String,
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub provides: Vec<String>,
}

fn content(
    kind: &str,
    name: impl Into<String>,
    description: impl Into<String>,
) -> CapabilityContentInfo {
    let name = name.into();
    CapabilityContentInfo {
        kind: kind.into(),
        display_name: name.clone(),
        name,
        description: description.into(),
        provides: Vec::new(),
    }
}

pub(super) fn manifest_contents(
    manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest,
) -> Vec<CapabilityContentInfo> {
    let mut items = Vec::new();
    items.extend(manifest.tools.iter().map(|entry| {
        content(
            "Tool",
            &entry.descriptor.call_name,
            &entry.descriptor.description,
        )
    }));
    for (kind, names) in [
        ("Plugin", &manifest.plugins),
        ("Resource", &manifest.resources),
        ("Permission", &manifest.permissions),
    ] {
        items.extend(names.iter().map(|name| content(kind, name, "")));
    }
    items.extend(
        manifest
            .pages
            .iter()
            .map(|page| content("Page", &page.id, &page.title)),
    );
    items.extend(manifest.mcp.iter().map(|mcp| content("Mcp", &mcp.id, "")));
    items.extend(manifest.oauth2_providers.iter().map(|provider| {
        let scopes = provider
            .scopes
            .iter()
            .map(|scope| format!("{} ({})", scope.name, scope.id))
            .collect::<Vec<_>>()
            .join(", ");
        let description = if scopes.is_empty() {
            provider.account_kind.clone()
        } else {
            format!("{} · {}", provider.account_kind, scopes)
        };
        let mut item = content("OAuthProvider", &provider.id, description);
        item.display_name = provider.display_name.clone();
        item.provides = provider
            .scopes
            .iter()
            .map(|scope| scope.id.clone())
            .collect();
        item
    }));
    items.extend(
        manifest
            .extension_points
            .iter()
            .map(|point| content("Extension", &point.id, point.version.to_string())),
    );
    items.extend(manifest.implementations.iter().map(|implementation| {
        content(
            "Implementation",
            &implementation.id,
            &implementation.extension,
        )
    }));
    items.extend(
        manifest.dependencies.iter().map(|dependency| {
            content("Dependency", &dependency.id, dependency.version.to_string())
        }),
    );
    items
}

pub(super) fn installed_contents(
    path: &std::path::Path,
    manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest,
    locale: &str,
) -> Result<Vec<CapabilityContentInfo>, String> {
    let mut items = manifest_contents(manifest);
    items.extend(skills::skill_contents(path, manifest)?);
    items.extend(navigation_contents(path, manifest, locale)?);
    Ok(items)
}

pub(super) fn builtin_tool_descriptors(id: &str) -> Vec<eliteforge_agent_core::ToolDescriptor> {
    super::super::host::host_pack_registry::host_pack_registry()
        .get(id)
        .map(|pack| pack.tool_descriptors())
        .unwrap_or_default()
}

pub(super) fn builtin_contents(id: &str, locale: &str) -> Vec<CapabilityContentInfo> {
    let Some(pack) = super::super::host::host_pack_registry::host_pack_registry().get(id) else {
        return Vec::new();
    };
    let catalog_groups = pack.catalog_metadata().unwrap_or_default();
    let mut tools_by_plugin: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let mut items = Vec::new();
    for (plugin_id, entries) in catalog_groups {
        let plugin_tools = tools_by_plugin.entry(plugin_id).or_default();
        for entry in entries {
            plugin_tools.push(entry.descriptor.call_name.clone());
            items.push(content(
                "Tool",
                entry.descriptor.call_name,
                entry.descriptor.description,
            ));
        }
    }
    items.extend(
        pack.extra_contents()
            .into_iter()
            .map(|entry| content(entry.kind, entry.name, entry.description)),
    );
    // Keep detail contributions and the extension catalog on the same source.
    items.extend(
        super::pack_extension_implementations(locale)
            .into_iter()
            .filter(|implementation| implementation.provider_pack_id == id)
            .map(|implementation| {
                content(
                    "Implementation",
                    implementation.implementation,
                    format!(
                        "{}: {}",
                        implementation.extension_point, implementation.description
                    ),
                )
            }),
    );
    let plugin_items: Vec<_> = pack
        .plugins()
        .iter()
        .map(|plugin| {
            let own_tools = tools_by_plugin
                .get(plugin.id)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            plugin_content(plugin, own_tools, &items)
        })
        .collect();
    items.extend(plugin_items);
    items
}

fn plugin_content(
    meta: &super::super::host::host_pack_registry::HostPluginMeta,
    own_tools: &[String],
    contents: &[CapabilityContentInfo],
) -> CapabilityContentInfo {
    let mut item = content("Plugin", meta.id, meta.description);
    item.display_name = meta.name_key.into();
    item.provides = meta.provides.iter().map(|name| (*name).into()).collect();
    for tool_name in own_tools {
        if !item.provides.contains(tool_name) {
            item.provides.push(tool_name.clone());
        }
    }
    if meta.provides_pack_resources_and_skills {
        for entry in contents {
            if matches!(entry.kind.as_str(), "Resource" | "Skill")
                && !item.provides.contains(&entry.name)
            {
                item.provides.push(entry.name.clone());
            }
        }
    }
    item
}

pub(super) fn plugin_display_name(id: &str, locale: &str) -> Option<String> {
    let meta = super::super::host::host_pack_registry::host_pack_registry().plugin_meta(id)?;
    Some(tron_i18n::translate(locale, meta.name_key).into_owned())
}

pub(super) fn navigation_contents(
    path: &std::path::Path,
    manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest,
    locale: &str,
) -> Result<Vec<CapabilityContentInfo>, String> {
    let navigation = super::super::host::host_navigation::read_navigation(path, manifest)?;
    let mut items = Vec::new();
    for surface in super::super::host::host_surfaces::read_surfaces(path, manifest)? {
        // Which slots contribute pages to the content catalog is part of the
        // slot spec, not a hardcoded slot comparison here.
        let Some(kind) = surface.slot_spec().and_then(|spec| spec.catalog_kind) else {
            continue;
        };
        let mut item = content(kind, &surface.id, "");
        item.display_name = surface.title_for(locale);
        items.push(item);
    }
    for domain in &navigation.domains {
        let mut item = content(
            "NavigationDomain",
            &domain.code,
            domain.description.localized().value(locale),
        );
        item.display_name = domain.name.localized().value(locale).into();
        items.push(item);
    }
    for menu in &navigation.menus {
        let mut item = content(
            "NavigationMenu",
            &menu.code,
            menu.description.localized().value(locale),
        );
        item.display_name = menu.name.localized().value(locale).into();
        items.push(item);
    }
    for (domain, layout) in &navigation.layouts {
        let mut item = content("NavigationLayout", domain, "");
        item.provides = layout.iter().map(|item| item.menu_code.clone()).collect();
        items.push(item);
    }
    Ok(items)
}
