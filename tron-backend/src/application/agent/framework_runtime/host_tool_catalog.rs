//! Tool settings consume inert metadata, independently of execution runtimes.
use super::*;
use crate::application::capability::CapabilityResourceKind;
use crate::domain::agent::ToolCatalogIssue;
use std::collections::BTreeSet;

type CatalogEntries = Vec<(fw::ToolCatalogEntry, fw::ToolSource)>;

#[derive(Default)]
pub(super) struct ToolCatalogMetadata {
    pub imported: Option<ImportedToolCatalog>,
    pub initialized: bool,
    pub generation: u64,
}

#[derive(Clone, Default)]
pub(super) struct ImportedToolCatalog {
    entries: CatalogEntries,
    pack_ids: BTreeSet<String>,
    issues: Vec<ToolCatalogIssue>,
}

impl ImportedToolCatalog {
    pub(super) fn entries(&self) -> &CatalogEntries {
        &self.entries
    }

    pub fn add(&mut self, manifest: &eliteforge_agent_capability_runtime::CapabilityPackManifest) {
        self.pack_ids.insert(manifest.id.clone());
        let providers = manifest
            .implementations
            .iter()
            .filter(|implementation| implementation.extension == "framework.tool-provider")
            .map(|implementation| implementation.id.clone())
            .collect::<Vec<_>>();
        // A single declared provider has an unambiguous origin. Otherwise keep
        // ownership at package level until runtime discovery resolves it.
        let provider_id = (providers.len() == 1)
            .then(|| providers[0].clone())
            .or_else(|| (manifest.plugins.len() == 1).then(|| manifest.plugins[0].clone()));
        if manifest.tools.is_empty() && !providers.is_empty() {
            self.issues.push(ToolCatalogIssue {
                blocks_tool: false,
                tool_code: None,
                tool_name: None,
                provider_id: provider_id.clone(),
                pack_id: Some(manifest.id.clone()),
                message: "Tool provider has no static catalog. Refresh to discover its tools."
                    .into(),
            });
        }
        let source = fw::ToolSource {
            provider_id: provider_id.clone(),
            plugin_id: provider_id,
            pack_id: Some(manifest.id.clone()),
            adapter_id: None,
        };
        self.entries
            .extend(manifest.tools.iter().cloned().map(|mut entry| {
                apply_pack_tool_defaults(&mut entry, &manifest.id, &manifest.name);
                (entry, source.clone())
            }));
        // Tier 1 declarative HTTP tools are materialized from `http_tools`, not
        // from the static `tools` catalog. Project them into the same inert
        // catalog so settings/authority see one entry per tool without waiting
        // for a runtime discovery pass (same id / call name / description /
        // permission source as a materialized HTTP binding).
        for declaration in &manifest.http_tools {
            let call_name = http_declaration_call_name(declaration);
            let input_schema = if declaration.input_schema.is_null() {
                serde_json::json!({"type": "object"})
            } else {
                declaration.input_schema.clone()
            };
            let operation_kind = match declaration.operation_kind {
                eliteforge_agent_capability_runtime::DeclarativeHttpOperationKind::Query => {
                    fw::ToolOperationKind::Query
                }
                eliteforge_agent_capability_runtime::DeclarativeHttpOperationKind::Command => {
                    fw::ToolOperationKind::Command
                }
            };
            let mut entry = fw::ToolCatalogEntry {
                descriptor: fw::ToolDescriptor::new(
                    declaration.id.clone(),
                    call_name,
                    declaration.description.clone(),
                    input_schema,
                )
                .with_operation_kind(operation_kind),
                domain_code: None,
                category: None,
            };
            apply_pack_tool_defaults(&mut entry, &manifest.id, &manifest.name);
            if let Some((existing, _)) = self.entries.iter().find(|(other, _)| {
                other.descriptor.id == entry.descriptor.id
                    || other.descriptor.call_name == entry.descriptor.call_name
            }) {
                self.issues.push(ToolCatalogIssue {
                    blocks_tool: false,
                    tool_code: Some(entry.descriptor.id.clone()),
                    tool_name: Some(entry.descriptor.call_name.clone()),
                    provider_id: source.provider_id.clone(),
                    pack_id: Some(manifest.id.clone()),
                    message: format!(
                        "HTTP tool {} conflicts with tool {} in the catalog",
                        declaration.id, existing.descriptor.id
                    ),
                });
                continue;
            }
            self.entries.push((entry, source.clone()));
        }
    }
}

/// Category identity for tools a capability pack contributes without declaring
/// their own category or domain. Both locales use the manifest display name.
pub(super) fn pack_default_category(pack_id: &str, pack_name: &str) -> fw::ToolCategory {
    let mut names = std::collections::BTreeMap::new();
    names.insert("zh-CN".to_owned(), pack_name.to_owned());
    names.insert("en-US".to_owned(), pack_name.to_owned());
    fw::ToolCategory::new(format!("pack.{pack_id}"), names)
}

pub(super) fn pack_default_domain(pack_id: &str) -> String {
    format!("pack.{pack_id}")
}

/// Default the category/domain of a pack tool independently. Providers such as
/// WASM already set a `domain_code` namespace but no category, so the two
/// defaults cannot be gated on both being absent. Explicit provider categories
/// (and their namespaces) keep working.
pub(super) fn apply_pack_tool_defaults(
    entry: &mut fw::ToolCatalogEntry,
    pack_id: &str,
    pack_name: &str,
) {
    if entry.category.is_none() {
        entry.category = Some(pack_default_category(pack_id, pack_name));
    }
    // A runtime provider (WASM/native) receives the pack id as its host
    // namespace; normalise that provenance to the pack.<id> domain the host
    // assigns to every pack-owned tool. Explicit provider domains are kept.
    if entry.domain_code.is_none() || entry.domain_code.as_deref() == Some(pack_id) {
        entry.domain_code = Some(pack_default_domain(pack_id));
    }
}

/// Mirror of the Tier 1 HTTP factory's call-name derivation so the catalog
/// entry and the materialized model function name stay identical.
pub(super) fn http_declaration_call_name(
    declaration: &eliteforge_agent_capability_runtime::DeclarativeHttpToolDeclaration,
) -> String {
    let raw = declaration
        .call_name
        .as_deref()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(declaration.id.as_str());
    let safe: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if !safe.is_empty() && safe.len() <= 64 {
        return safe;
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(raw.as_bytes());
    let short: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("http_tool_{short}")
}

async fn builtin_metadata() -> Result<&'static CatalogEntries, String> {
    static CATALOG: OnceCell<CatalogEntries> = OnceCell::const_new();
    CATALOG
        .get_or_try_init(|| async {
            let mut entries = Vec::new();
            let registry = super::host_pack_registry::host_pack_registry();
            for pack in registry.all() {
                let meta = pack.meta();
                for (plugin_id, tools) in pack.catalog_metadata()? {
                    let source = fw::ToolSource {
                        provider_id: Some(registry.tool_provider_id(&plugin_id)),
                        pack_id: Some(meta.id.to_owned()),
                        plugin_id: Some(plugin_id),
                        adapter_id: None,
                    };
                    entries.extend(tools.into_iter().map(|entry| (entry, source.clone())));
                }
            }
            Ok(entries)
        })
        .await
}

impl FrameworkHost {
    pub(super) fn invalidate_tool_metadata(&self) {
        let mut metadata = self.0.tool_catalog_metadata.write().unwrap();
        metadata.imported = None;
        metadata.initialized = false;
        metadata.generation = metadata.generation.wrapping_add(1);
    }

    pub(super) async fn ensure_tool_metadata(&self) -> Result<(), String> {
        let (imported, generation) = {
            let metadata = self.0.tool_catalog_metadata.read().unwrap();
            if metadata.initialized {
                return Ok(());
            }
            (
                metadata
                    .imported
                    .clone()
                    .ok_or("Capability metadata is unavailable. Refresh the tool catalog.")?,
                metadata.generation,
            )
        };
        let mut entries = builtin_metadata()
            .await?
            .iter()
            .filter(|(_, source)| {
                source
                    .pack_id
                    .as_deref()
                    .is_none_or(|id| !Self::builtin_pack(id) || self.is_pack_installed(id))
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut issues = imported.issues;
        let bundled =
            crate::application::agent::BusinessToolCatalog::list_tools(None, None, "en-US");
        let mut ids = entries
            .iter()
            .map(|(entry, _)| entry.descriptor.id.clone())
            .collect::<BTreeSet<_>>();
        let mut names = entries
            .iter()
            .map(|(entry, _)| entry.descriptor.call_name.clone())
            .collect::<BTreeSet<_>>();
        for (entry, source) in imported.entries {
            if bundled.iter().any(|tool| {
                tool.tool_code == entry.descriptor.id
                    || tool.tool_name == entry.descriptor.call_name
            }) || ids.contains(&entry.descriptor.id)
                || names.contains(&entry.descriptor.call_name)
            {
                issues.push(ToolCatalogIssue {
                    blocks_tool: false,
                    tool_code: Some(entry.descriptor.id.clone()),
                    tool_name: Some(entry.descriptor.call_name.clone()),
                    provider_id: source.provider_id,
                    pack_id: source.pack_id,
                    message: format!("Tool {} conflicts with another tool", entry.descriptor.id),
                });
                continue;
            }
            ids.insert(entry.descriptor.id.clone());
            names.insert(entry.descriptor.call_name.clone());
            entries.push((entry, source));
        }
        self.register_tool_catalog_metadata(&entries, issues, &imported.pack_ids, Some(generation))
    }

    pub(super) fn register_tool_catalog_metadata(
        &self,
        entries: &CatalogEntries,
        mut issues: Vec<ToolCatalogIssue>,
        installed: &BTreeSet<String>,
        expected_generation: Option<u64>,
    ) -> Result<(), String> {
        self.ensure_open()?;
        let mut metadata = self.0.tool_catalog_metadata.write().unwrap();
        if let Some(generation) = expected_generation {
            if metadata.generation != generation {
                return Err(
                    "Capability catalog changed while loading metadata. Refresh to retry.".into(),
                );
            }
            if metadata.initialized {
                return Ok(());
            }
        }
        let (Some(resources), Some(management)) = (
            self.0.capability_resources.get(),
            self.0.agent_management.get(),
        ) else {
            return Ok(());
        };
        let (records, registration_issues) =
            management.register_tool_catalog_entries(entries, installed)?;
        issues.extend(registration_issues);
        for issue in &issues {
            tracing::warn!(tool_code = ?issue.tool_code, provider_id = ?issue.provider_id,
                pack_id = ?issue.pack_id, error = %issue.message, "Tool catalog entry could not be loaded");
            if issue.blocks_tool
                && let Some(pack_id) = issue.pack_id.as_deref()
                && !Self::builtin_pack(pack_id)
                && !self.pack_unavailable(pack_id)
            {
                self.record_pack_failure(pack_id, issue.message.clone(), true);
            }
        }
        let owned = records
            .into_iter()
            .filter_map(|record| {
                record.source.pack_id.and_then(|pack_id| {
                    if Self::builtin_pack(&pack_id) && !self.is_pack_installed(&pack_id) {
                        return None;
                    }
                    let available = self.is_pack_active(&pack_id);
                    Some(crate::application::capability::CapabilityResource {
                        pack_id,
                        kind: CapabilityResourceKind::Tool,
                        code: record.tool_code,
                        available,
                    })
                })
            })
            .collect::<Vec<_>>();
        resources.register(&owned)?;
        *self.0.tool_catalog_issues.write().unwrap() = issues;
        metadata.initialized = true;
        Ok(())
    }
}
