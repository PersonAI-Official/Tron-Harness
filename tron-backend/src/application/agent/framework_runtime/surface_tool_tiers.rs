//! Capability-surface tool runtimes as pluggable strategies.
//!
//! A surface tool can come from the declarative/provider runtime, the WASM
//! backend, or a Tier 1 MCP server. [`SurfaceToolTier`] gives each runtime one
//! place to answer ownership, listing and invocation questions, and
//! [`SURFACE_TOOL_TIERS`] is the single static registry consulted by
//! `surface_tools` / `surface_invoke` and by the tool-event ownership index.
//! Adding another runtime only means adding one implementation and one registry
//! entry — no per-runtime `if`/`match` in the surface service.
use super::*;
use crate::application::capability::surface_runtime::{SurfaceToolExecution, SurfaceToolInfo};
use crate::application::mcp::SurfaceMcpInvokeError;
use async_trait::async_trait;
use eliteforge_agent_capability_runtime::CapabilityPackManifest;

/// Per-request inputs shared by a tier's listing and invocation paths.
pub(crate) struct SurfaceToolContext<'a> {
    pub(crate) host: &'a FrameworkHost,
    pub(crate) pack_id: &'a str,
    pub(crate) manifest: &'a CapabilityPackManifest,
    pub(crate) locale: &'a str,
    pub(crate) user_code: Option<&'a str>,
    pub(crate) workspace_code: Option<&'a str>,
    /// Framework services resolved once by the caller. `None` (resolution
    /// failed) only disables the provider/WASM tiers; MCP listing still works.
    pub(crate) services: Option<&'a eliteforge_agent_plugin_core::ServiceRegistry>,
}

/// One direct surface invocation request routed across the tier registry.
pub(crate) struct SurfaceToolInvocation<'a> {
    pub(crate) context: &'a SurfaceToolContext<'a>,
    pub(crate) requested: &'a str,
    pub(crate) arguments: &'a serde_json::Value,
    pub(crate) run: &'a fw::RunContext,
}

/// One runtime strategy for pack-owned surface tools.
///
/// `list_tools` and `invoke_tool` are boxed by `async_trait` so the static
/// registry can hold heterogeneous tiers in one object-safe table.
#[async_trait]
pub(crate) trait SurfaceToolTier: Send + Sync {
    /// True when the manifest declaration statically owns `name`, used to
    /// validate `matchTools` at declaration time without a runtime catalog.
    fn owns_declared_name(&self, manifest: &CapabilityPackManifest, name: &str) -> bool;

    /// True when a runtime tool identity belongs to this manifest. `mcp_owner`
    /// is the longest MCP server id that prefixes the tool name across every
    /// installed manifest and platform MCP server.
    fn owns_runtime_tool(
        &self,
        manifest: &CapabilityPackManifest,
        tool_id: &str,
        call_name: &str,
        mcp_owner: Option<&str>,
    ) -> bool;

    /// Advertise this tier's pack-owned tools.
    async fn list_tools(&self, context: &SurfaceToolContext<'_>) -> Vec<SurfaceToolInfo>;

    /// Invoke `requested`, or return `Ok(None)` when this tier does not own the
    /// name so the next registered tier is consulted.
    async fn invoke_tool(
        &self,
        invocation: &SurfaceToolInvocation<'_>,
    ) -> Result<Option<SurfaceToolExecution>, SurfaceToolError>;
}

/// The single static tier table, evaluated in declaration order.
///
/// Order decides name precedence only: declarative/provider tools, then WASM
/// guest tools, then Tier 1 MCP tools. Registering a new runtime is one entry.
pub(crate) static SURFACE_TOOL_TIERS: [&dyn SurfaceToolTier; 3] =
    [&ProviderToolTier, &WasmToolTier, &McpToolTier];

fn default_category(pack_id: &str) -> String {
    format!("pack.{pack_id}")
}

fn is_wasm_backend(manifest: &CapabilityPackManifest) -> bool {
    manifest.backend.as_ref().is_some_and(|backend| {
        backend.kind() == eliteforge_agent_capability_runtime::BackendKind::Wasm
    })
}

fn wasm_tools_provider_id(manifest: &CapabilityPackManifest) -> String {
    format!("{}.wasm-tools", manifest.id)
}

/// Exact descriptor identity: the descriptor id or its model call name.
fn descriptor_matches(descriptor: &fw::ToolDescriptor, requested: &str) -> bool {
    descriptor.id == requested || descriptor.call_name == requested
}

/// Manifest-declared tools (`manifest.tools` / `http_tools`) plus every
/// framework `ToolProviderService` lease owned by the pack. The WASM provider
/// lease is handled by [`WasmToolTier`] so that runtime has a single owner.
struct ProviderToolTier;

#[async_trait]
impl SurfaceToolTier for ProviderToolTier {
    fn owns_declared_name(&self, manifest: &CapabilityPackManifest, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        manifest
            .tools
            .iter()
            .any(|entry| entry.descriptor.id == name || entry.descriptor.call_name == name)
            || manifest.http_tools.iter().any(|declaration| {
                declaration.id == name || http_declaration_call_name(declaration) == name
            })
    }

    fn owns_runtime_tool(
        &self,
        manifest: &CapabilityPackManifest,
        tool_id: &str,
        call_name: &str,
        _mcp_owner: Option<&str>,
    ) -> bool {
        manifest
            .tools
            .iter()
            .any(|entry| entry.descriptor.id == tool_id || entry.descriptor.call_name == call_name)
            || manifest.http_tools.iter().any(|declaration| {
                declaration.id == tool_id
                    || http_declaration_call_name(declaration) == call_name
                    || declaration.id == call_name
            })
            || manifest.plugins.iter().any(|plugin| plugin == tool_id)
    }

    async fn list_tools(&self, context: &SurfaceToolContext<'_>) -> Vec<SurfaceToolInfo> {
        let default_category = default_category(context.pack_id);
        let mut tools = Vec::new();
        for entry in &context.manifest.tools {
            tools.push(SurfaceToolInfo {
                id: entry.descriptor.id.clone(),
                call_name: entry.descriptor.call_name.clone(),
                description: entry.descriptor.description.clone(),
                input_schema: entry.descriptor.input_schema.clone(),
                category: Some(
                    entry
                        .category
                        .as_ref()
                        .map(|category| category.code.clone())
                        .unwrap_or_else(|| default_category.clone()),
                ),
            });
        }
        for declaration in &context.manifest.http_tools {
            let input_schema = if declaration.input_schema.is_null() {
                serde_json::json!({"type": "object"})
            } else {
                declaration.input_schema.clone()
            };
            tools.push(SurfaceToolInfo {
                id: declaration.id.clone(),
                call_name: http_declaration_call_name(declaration),
                description: declaration.description.clone(),
                input_schema,
                category: Some(default_category.clone()),
            });
        }
        let Some(services) = context.services else {
            return tools;
        };
        let Ok((options, run)) = context.host.surface_run_context(
            context.locale,
            context.user_code,
            context.workspace_code,
        ) else {
            return tools;
        };
        let _options = options;
        let provider_ids = services.providers::<fw::ToolProviderService>();
        let providers = services.all::<fw::ToolProviderService>();
        for (plugin_id, provider) in provider_ids.iter().zip(providers.iter()) {
            if plugin_id == &wasm_tools_provider_id(context.manifest) {
                continue;
            }
            if !surface_provider_owned_by_pack(context.manifest, plugin_id) {
                continue;
            }
            let mut lease = match provider.0.lease(&run).await {
                Ok(lease) => lease,
                Err(error) => {
                    tracing::warn!(pack_id = context.pack_id, provider = %plugin_id, %error, "capability surface tool listing could not lease provider");
                    continue;
                }
            };
            for tool in &lease.tools {
                tools.push(SurfaceToolInfo {
                    id: tool.descriptor.id.clone(),
                    call_name: tool.descriptor.call_name.clone(),
                    description: tool.descriptor.description.clone(),
                    input_schema: tool.descriptor.input_schema.clone(),
                    category: Some(
                        tool.category
                            .as_ref()
                            .map(|category| category.code.clone())
                            .unwrap_or_else(|| default_category.clone()),
                    ),
                });
            }
            let _ = lease.close(Duration::from_secs(5)).await;
        }
        tools
    }

    async fn invoke_tool(
        &self,
        invocation: &SurfaceToolInvocation<'_>,
    ) -> Result<Option<SurfaceToolExecution>, SurfaceToolError> {
        let context = invocation.context;
        let Some(services) = context.services else {
            return Ok(None);
        };
        let provider_ids = services.providers::<fw::ToolProviderService>();
        let providers = services.all::<fw::ToolProviderService>();
        for (plugin_id, provider) in provider_ids.iter().zip(providers.iter()) {
            if plugin_id == &wasm_tools_provider_id(context.manifest) {
                continue;
            }
            if !surface_provider_owned_by_pack(context.manifest, plugin_id) {
                continue;
            }
            let mut lease = match provider.0.lease(invocation.run).await {
                Ok(lease) => lease,
                Err(error) => {
                    tracing::warn!(pack_id = context.pack_id, provider = %plugin_id, %error, "capability surface invocation could not lease provider");
                    continue;
                }
            };
            let matched = lease
                .tools
                .iter()
                .find(|tool| descriptor_matches(&tool.descriptor, invocation.requested))
                .map(|tool| (tool.descriptor.clone(), tool.executor.clone()));
            let Some((descriptor, executor)) = matched else {
                let _ = lease.close(Duration::from_secs(5)).await;
                continue;
            };
            if let Err(error) = context.host.surface_authorize_tool(&descriptor.call_name) {
                let _ = lease.close(Duration::from_secs(5)).await;
                return Err(error);
            }
            if let Err(error) =
                surface_validate_arguments(&descriptor.input_schema, invocation.arguments)
            {
                let _ = lease.close(Duration::from_secs(5)).await;
                return Err(error);
            }
            let result = executor
                .call(invocation.arguments.clone(), invocation.run)
                .await;
            let _ = lease.close(Duration::from_secs(5)).await;
            return match result {
                Ok(output) => Ok(Some(SurfaceToolExecution {
                    tool_name: descriptor.call_name.clone(),
                    call_name: descriptor.call_name.clone(),
                    ok: !output.is_error,
                    output: surface_tool_output_value(&output),
                })),
                Err(error) => Err(surface_tool_error(error)),
            };
        }
        Ok(None)
    }
}

/// Tier 2b WASM guest tools: the pack's `{pack}.wasm-tools` provider lease,
/// with a direct `BackendInstance` fallback when the framework provider lease
/// is unavailable.
struct WasmToolTier;

#[async_trait]
impl SurfaceToolTier for WasmToolTier {
    fn owns_declared_name(&self, manifest: &CapabilityPackManifest, name: &str) -> bool {
        let name = name.trim();
        if !is_wasm_backend(manifest) {
            return false;
        }
        if let Some(rest) = name.strip_prefix(&format!("{}__", manifest.id)) {
            if !rest.is_empty()
                && rest
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
            {
                return true;
            }
        }
        if let Some(rest) = name.strip_prefix(&format!("wasm/{}/", manifest.id)) {
            if !rest.is_empty() {
                return true;
            }
        }
        false
    }

    fn owns_runtime_tool(
        &self,
        manifest: &CapabilityPackManifest,
        tool_id: &str,
        call_name: &str,
        _mcp_owner: Option<&str>,
    ) -> bool {
        is_wasm_backend(manifest)
            && (tool_id.starts_with(&format!("wasm/{}/", manifest.id))
                || call_name.starts_with(&format!("{}__", manifest.id)))
    }

    async fn list_tools(&self, context: &SurfaceToolContext<'_>) -> Vec<SurfaceToolInfo> {
        if !is_wasm_backend(context.manifest) {
            return Vec::new();
        }
        let default_category = default_category(context.pack_id);
        let mut tools = Vec::new();
        let Some(services) = context.services else {
            return tools;
        };
        if let Ok((options, run)) = context.host.surface_run_context(
            context.locale,
            context.user_code,
            context.workspace_code,
        ) {
            let _options = options;
            let provider_ids = services.providers::<fw::ToolProviderService>();
            let providers = services.all::<fw::ToolProviderService>();
            for (plugin_id, provider) in provider_ids.iter().zip(providers.iter()) {
                if plugin_id != &wasm_tools_provider_id(context.manifest) {
                    continue;
                }
                let mut lease = match provider.0.lease(&run).await {
                    Ok(lease) => lease,
                    Err(error) => {
                        tracing::warn!(pack_id = context.pack_id, provider = %plugin_id, %error, "capability surface tool listing could not lease WASM provider");
                        continue;
                    }
                };
                for tool in &lease.tools {
                    tools.push(SurfaceToolInfo {
                        id: tool.descriptor.id.clone(),
                        call_name: tool.descriptor.call_name.clone(),
                        description: tool.descriptor.description.clone(),
                        input_schema: tool.descriptor.input_schema.clone(),
                        category: Some(
                            tool.category
                                .as_ref()
                                .map(|category| category.code.clone())
                                .unwrap_or_else(|| default_category.clone()),
                        ),
                    });
                }
                let _ = lease.close(Duration::from_secs(5)).await;
            }
        }
        // Fallback for a WASM pack whose provider lease failed: ask the live
        // BackendInstance directly so its tools stay discoverable.
        if tools.is_empty() {
            let directory =
                eliteforge_agent_capability_runtime::CapabilityInstanceDirectory::from_services(
                    services,
                );
            if let Some(instance) = directory.find_by_pack_id(context.pack_id) {
                if let Ok(definitions) = instance.wasm_list_tools().await {
                    for definition in definitions {
                        tools.push(SurfaceToolInfo {
                            id: format!("wasm/{}/{}", context.pack_id, definition.name),
                            call_name: wasm_model_call_name(context.pack_id, &definition.name),
                            description: definition.description.clone(),
                            input_schema: definition.input_schema.clone(),
                            category: Some(default_category.clone()),
                        });
                    }
                }
            }
        }
        tools
    }

    async fn invoke_tool(
        &self,
        invocation: &SurfaceToolInvocation<'_>,
    ) -> Result<Option<SurfaceToolExecution>, SurfaceToolError> {
        let context = invocation.context;
        if !is_wasm_backend(context.manifest) {
            return Ok(None);
        }
        let Some(services) = context.services else {
            return Ok(None);
        };
        let provider_ids = services.providers::<fw::ToolProviderService>();
        let providers = services.all::<fw::ToolProviderService>();
        for (plugin_id, provider) in provider_ids.iter().zip(providers.iter()) {
            if plugin_id != &wasm_tools_provider_id(context.manifest) {
                continue;
            }
            let mut lease = match provider.0.lease(invocation.run).await {
                Ok(lease) => lease,
                Err(error) => {
                    tracing::warn!(pack_id = context.pack_id, provider = %plugin_id, %error, "capability surface invocation could not lease WASM provider");
                    continue;
                }
            };
            let matched = lease
                .tools
                .iter()
                .find(|tool| {
                    wasm_binding_matches(context.pack_id, &tool.descriptor, invocation.requested)
                })
                .map(|tool| (tool.descriptor.clone(), tool.executor.clone()));
            let Some((descriptor, executor)) = matched else {
                let _ = lease.close(Duration::from_secs(5)).await;
                continue;
            };
            if let Err(error) = context.host.surface_authorize_tool(&descriptor.call_name) {
                let _ = lease.close(Duration::from_secs(5)).await;
                return Err(error);
            }
            if let Err(error) =
                surface_validate_arguments(&descriptor.input_schema, invocation.arguments)
            {
                let _ = lease.close(Duration::from_secs(5)).await;
                return Err(error);
            }
            let result =
                if let Some(guest_name) = wasm_guest_tool_name(context.pack_id, &descriptor) {
                    let directory =
                    eliteforge_agent_capability_runtime::CapabilityInstanceDirectory::from_services(
                        services,
                    );
                    let Some(instance) = directory.find_by_pack_id(context.pack_id) else {
                        let _ = lease.close(Duration::from_secs(5)).await;
                        return Err(SurfaceToolError::Failed(
                            "WASM capability instance is unavailable".into(),
                        ));
                    };
                    eliteforge_agent_capability_runtime::invoke_tool_for_host(
                        &instance,
                        &guest_name,
                        invocation.arguments.clone(),
                        invocation.run,
                    )
                    .await
                } else {
                    executor
                        .call(invocation.arguments.clone(), invocation.run)
                        .await
                };
            let _ = lease.close(Duration::from_secs(5)).await;
            return match result {
                Ok(output) => Ok(Some(SurfaceToolExecution {
                    tool_name: descriptor.call_name.clone(),
                    call_name: descriptor.call_name.clone(),
                    ok: !output.is_error,
                    output: surface_tool_output_value(&output),
                })),
                Err(error) => Err(surface_tool_error(error)),
            };
        }
        // Direct WASM fallback: the provider lease path could be unavailable
        // while the live instance still exposes the guest tool.
        let directory =
            eliteforge_agent_capability_runtime::CapabilityInstanceDirectory::from_services(
                services,
            );
        if let Some(instance) = directory.find_by_pack_id(context.pack_id) {
            if let Ok(definitions) = instance.wasm_list_tools().await {
                if let Some(definition) = definitions.iter().find(|definition| {
                    definition.name == invocation.requested
                        || wasm_model_call_name(context.pack_id, &definition.name)
                            == invocation.requested
                        || format!("wasm/{}/{}", context.pack_id, definition.name)
                            == invocation.requested
                }) {
                    let call_name = wasm_model_call_name(context.pack_id, &definition.name);
                    context.host.surface_authorize_tool(&call_name)?;
                    surface_validate_arguments(&definition.input_schema, invocation.arguments)?;
                    return match eliteforge_agent_capability_runtime::invoke_tool_for_host(
                        &instance,
                        &definition.name,
                        invocation.arguments.clone(),
                        invocation.run,
                    )
                    .await
                    {
                        Ok(output) => Ok(Some(SurfaceToolExecution {
                            tool_name: call_name.clone(),
                            call_name,
                            ok: !output.is_error,
                            output: surface_tool_output_value(&output),
                        })),
                        Err(error) => Err(surface_tool_error(error)),
                    };
                }
            }
        }
        Ok(None)
    }
}

/// Tier 1 MCP tools declared by the pack's `manifest.mcp` servers, reached
/// through `McpService` (the framework MCP plugin is disabled in Tron).
struct McpToolTier;

#[async_trait]
impl SurfaceToolTier for McpToolTier {
    fn owns_declared_name(&self, manifest: &CapabilityPackManifest, name: &str) -> bool {
        let name = name.trim();
        // Tier 1 MCP tool names are only discovered at runtime, so validate the
        // stable prefix derived from the declared server code:
        // `mcp_<sanitized server id>_<sanitized remote tool name>` (or the
        // `tron.`-prefixed tool id form).
        let known_servers: BTreeSet<String> = manifest
            .mcp
            .iter()
            .map(|declaration| declaration.id.clone())
            .collect();
        let Some(owner) = longest_mcp_server_for_tool(name, &known_servers) else {
            return false;
        };
        let base = name.strip_prefix("tron.").unwrap_or(name);
        let prefix = format!("mcp_{}_", sanitize_tool_segment(&owner));
        let rest = base.strip_prefix(&prefix).unwrap_or("");
        manifest
            .mcp
            .iter()
            .any(|declaration| declaration.id == owner)
            && !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    }

    fn owns_runtime_tool(
        &self,
        manifest: &CapabilityPackManifest,
        _tool_id: &str,
        _call_name: &str,
        mcp_owner: Option<&str>,
    ) -> bool {
        // MCP runtime tool names are `mcp_<server>_<tool>`, which is ambiguous
        // when one server id is a prefix of another (for example `git` and
        // `git_lab`). `mcp_owner` is the longest server id among all installed
        // manifests and platform MCP servers that prefixes this tool name; only
        // that server's pack may claim the event.
        mcp_owner.is_some_and(|owner| {
            manifest
                .mcp
                .iter()
                .any(|declaration| declaration.id == owner)
        })
    }

    async fn list_tools(&self, context: &SurfaceToolContext<'_>) -> Vec<SurfaceToolInfo> {
        let server_codes = surface_mcp_server_codes(context.manifest);
        if server_codes.is_empty() {
            return Vec::new();
        }
        let Some(mcp) = context.host.0.mcp.get().cloned() else {
            return Vec::new();
        };
        match mcp
            .surface_mcp_tools(
                context.pack_id,
                &server_codes,
                context.workspace_code,
                context.locale,
                context.user_code,
            )
            .await
        {
            Ok(items) => {
                let default_category = default_category(context.pack_id);
                items
                    .into_iter()
                    .map(|tool| SurfaceToolInfo {
                        id: tool.tool_id,
                        call_name: tool.call_name,
                        description: tool.description,
                        input_schema: tool.input_schema,
                        category: Some(default_category.clone()),
                    })
                    .collect()
            }
            Err(error) => {
                tracing::warn!(pack_id = context.pack_id, %error, "capability surface MCP tools could not be listed");
                Vec::new()
            }
        }
    }

    async fn invoke_tool(
        &self,
        invocation: &SurfaceToolInvocation<'_>,
    ) -> Result<Option<SurfaceToolExecution>, SurfaceToolError> {
        let context = invocation.context;
        let server_codes = surface_mcp_server_codes(context.manifest);
        if server_codes.is_empty() {
            return Ok(None);
        }
        let Some(mcp) = context.host.0.mcp.get().cloned() else {
            return Ok(None);
        };
        // Exactly one lease covers discovery, authorization, schema validation
        // and execution: the tool identity that was validated is the same one
        // that is called, and the remote tool cannot change in between.
        let mut session = mcp
            .surface_mcp_session(
                context.pack_id,
                &server_codes,
                context.workspace_code,
                context.locale,
                context.user_code,
            )
            .await
            .map_err(SurfaceToolError::Failed)?;
        let Some(index) = session.find(invocation.requested) else {
            session.close().await;
            return Ok(None);
        };
        let Some(tool) = session.tool(index).cloned() else {
            session.close().await;
            return Ok(None);
        };
        if let Err(error) = context.host.surface_authorize_tool(&tool.call_name) {
            session.close().await;
            return Err(error);
        }
        if let Err(error) = surface_validate_arguments(&tool.input_schema, invocation.arguments) {
            session.close().await;
            return Err(error);
        }
        let result = session
            .invoke(index, invocation.arguments.clone(), invocation.run)
            .await;
        session.close().await;
        match result {
            Ok(output) => Ok(Some(SurfaceToolExecution {
                tool_name: tool.call_name.clone(),
                call_name: tool.call_name,
                ok: !output.is_error,
                output: surface_tool_output_value(&output),
            })),
            Err(error) => Err(surface_mcp_invoke_error(error)),
        }
    }
}

/// WASM descriptor match: exact identity plus the guest aliases the WASM tool
/// provider derives (`<pack>__<guest>` model call name and
/// `wasm/<pack>/<guest>` descriptor id).
fn wasm_binding_matches(pack_id: &str, descriptor: &fw::ToolDescriptor, requested: &str) -> bool {
    if descriptor_matches(descriptor, requested) {
        return true;
    }
    if wasm_guest_tool_name(pack_id, descriptor).is_some() {
        if let Some((_, bare)) = descriptor.call_name.rsplit_once("__") {
            if bare == requested {
                return true;
            }
        }
        if descriptor
            .id
            .rsplit('/')
            .next()
            .is_some_and(|bare| bare == requested)
        {
            return true;
        }
    }
    false
}

fn wasm_guest_tool_name(pack_id: &str, descriptor: &fw::ToolDescriptor) -> Option<String> {
    descriptor
        .id
        .strip_prefix(&format!("wasm/{pack_id}/"))
        .map(str::to_owned)
}

/// Map an MCP invocation failure onto the surface error classes the HTTP layer
/// localizes (indeterminate outcomes must never be retried blindly).
fn surface_mcp_invoke_error(error: SurfaceMcpInvokeError) -> SurfaceToolError {
    match error {
        SurfaceMcpInvokeError::Indeterminate(detail) => SurfaceToolError::Indeterminate(detail),
        SurfaceMcpInvokeError::Failed(detail) => SurfaceToolError::Failed(detail),
    }
}
