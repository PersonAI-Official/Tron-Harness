//! Application service for the capability surface HTTP surface area.
//!
//! `CapabilitySurfaceService` composes the framework-host reads (surfaces
//! manifest, assets, iframe bundles, pack-owned tool dispatch, Tier 3 sidecar
//! calls) with persisted host permission grants and the shared
//! [`PackEventHub`]. HTTP handlers only translate DTOs and status codes.
use crate::application::agent::FrameworkHost;
use crate::application::agent::framework_runtime::{
    CapabilityPackAgentInfo, CapabilitySurface, CapabilitySurfacesManifest, SurfaceAsset,
    SurfaceIframeBundle, SurfacePackEntry, SurfaceToolError,
};
use crate::application::capability::pack_event_hub::PackEventHub;
use crate::application::capability::surface_grants::{
    CapabilitySurfaceGrantService, is_grantable_host_permission,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Structured reason a capability surface request was rejected as invalid.
/// HTTP maps each reason to its localized message; no raw detail is exposed.
#[derive(Debug, Clone, Copy)]
pub enum SurfaceInvalidRequest {
    /// The request body shape is invalid.
    Body,
    /// `arguments` must be a JSON object.
    Arguments,
    /// `method` must be a non-empty, bounded method name.
    Method,
    /// The permission is not a declared grantable `host.*` permission.
    Permission,
    /// Tool arguments do not match the declared input schema.
    ToolArguments,
    /// The optional workspace scope is not an active workspace.
    Workspace,
}

/// Error class returned by the surface application service; the HTTP handler
/// maps each variant to its status code and localized message.
#[derive(Debug, Clone)]
pub enum SurfaceApiError {
    /// The pack is not installed, enabled or currently available.
    PackUnavailable,
    /// A requested surface, asset, iframe bundle, tool or sidecar is missing.
    SurfaceUnavailable,
    /// The pack's `tron/surfaces.json` does not declare the required permission.
    PermissionRequired,
    /// Platform tool permission currently forbids this tool.
    ToolNotAllowed,
    /// The request is malformed for the given structured reason.
    InvalidRequest(SurfaceInvalidRequest),
    /// The tool outcome is unknown (timeout/trap/cancel); do not retry blindly.
    Indeterminate,
    /// Internal failure; the detail is for server logs only.
    Failed(String),
}

/// One pack-owned tool advertised by `GET .../tools`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceToolInfo {
    pub id: String,
    pub call_name: String,
    pub description: String,
    pub input_schema: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

/// Successful direct tool invocation payload.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceToolExecution {
    pub tool_name: String,
    pub call_name: String,
    pub ok: bool,
    pub output: Value,
}

/// `GET /api/v1/capabilities/surfaces` payload.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceCatalog {
    pub packs: Vec<SurfaceCatalogPack>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfaceCatalogPack {
    pub pack_id: String,
    pub name: String,
    pub version: String,
    pub digest: String,
    pub entry: Option<String>,
    pub style: Option<String>,
    pub surfaces: Vec<CapabilitySurface>,
    pub permissions: Vec<String>,
    pub grants: Vec<String>,
    pub agents: Vec<CapabilityPackAgentInfo>,
}

/// `GET/PUT .../permissions` payload.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfacePermissions {
    pub pack_id: String,
    pub declared: Vec<String>,
    pub grants: Vec<SurfacePermissionGrant>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SurfacePermissionGrant {
    pub permission: String,
    pub granted: bool,
}

/// Application-level facade over surface declarations, grants and events.
#[derive(Clone)]
pub struct CapabilitySurfaceService {
    host: FrameworkHost,
    grants: CapabilitySurfaceGrantService,
    events: Arc<PackEventHub>,
}

impl CapabilitySurfaceService {
    pub fn new(
        host: FrameworkHost,
        grants: CapabilitySurfaceGrantService,
        events: Arc<PackEventHub>,
    ) -> Self {
        Self {
            host,
            grants,
            events,
        }
    }

    pub fn event_hub(&self) -> Arc<PackEventHub> {
        self.events.clone()
    }

    pub fn is_pack_active(&self, pack_id: &str) -> bool {
        self.host.is_pack_active(pack_id)
    }

    fn active_declaration(
        &self,
        pack_id: &str,
    ) -> Result<Option<CapabilitySurfacesManifest>, SurfaceApiError> {
        if !self.host.is_pack_active(pack_id) {
            return Ok(None);
        }
        self.host
            .surface_declaration(pack_id)
            .map_err(SurfaceApiError::Failed)
    }

    /// Require `tools.call` / `backend.call` in the pack's validated
    /// `tron/surfaces.json.permissions`.
    fn require_surface_permission(
        &self,
        pack_id: &str,
        permission: &str,
    ) -> Result<(), SurfaceApiError> {
        if !self.host.is_pack_active(pack_id) {
            return Err(SurfaceApiError::PackUnavailable);
        }
        let Some(declaration) = self
            .host
            .surface_declaration(pack_id)
            .map_err(SurfaceApiError::Failed)?
        else {
            return Err(SurfaceApiError::PermissionRequired);
        };
        if declaration
            .permissions
            .iter()
            .any(|declared| declared == permission)
        {
            Ok(())
        } else {
            Err(SurfaceApiError::PermissionRequired)
        }
    }

    pub fn catalog(&self) -> Result<SurfaceCatalog, SurfaceApiError> {
        let entries = self
            .host
            .surface_pack_entries()
            .map_err(SurfaceApiError::Failed)?;
        let mut packs = Vec::with_capacity(entries.len());
        for entry in entries {
            packs.push(self.catalog_pack(entry)?);
        }
        Ok(SurfaceCatalog { packs })
    }

    fn catalog_pack(&self, entry: SurfacePackEntry) -> Result<SurfaceCatalogPack, SurfaceApiError> {
        let grants = self
            .grants
            .granted_host_permissions(&entry.pack_id, &entry.permissions)
            .map_err(SurfaceApiError::Failed)?;
        Ok(SurfaceCatalogPack {
            pack_id: entry.pack_id,
            name: entry.name,
            version: entry.version,
            digest: entry.digest,
            entry: entry.entry,
            style: entry.style,
            surfaces: entry.surfaces,
            permissions: entry.permissions,
            grants,
            agents: entry.agents,
        })
    }

    fn permissions_payload(
        &self,
        pack_id: &str,
        declared: &[String],
    ) -> Result<SurfacePermissions, SurfaceApiError> {
        let records = self.grants.list(pack_id).map_err(SurfaceApiError::Failed)?;
        let grants = declared
            .iter()
            .filter(|permission| is_grantable_host_permission(permission))
            .map(|permission| SurfacePermissionGrant {
                permission: permission.clone(),
                granted: records
                    .iter()
                    .any(|record| record.permission == *permission && record.granted),
            })
            .collect();
        Ok(SurfacePermissions {
            pack_id: pack_id.to_owned(),
            declared: declared.to_vec(),
            grants,
        })
    }

    pub fn permissions(&self, pack_id: &str) -> Result<SurfacePermissions, SurfaceApiError> {
        let Some(declaration) = self.active_declaration(pack_id)? else {
            return Err(SurfaceApiError::PackUnavailable);
        };
        self.permissions_payload(pack_id, &declaration.permissions)
    }

    pub fn update_permissions(
        &self,
        pack_id: &str,
        grants: &BTreeMap<String, bool>,
    ) -> Result<SurfacePermissions, SurfaceApiError> {
        let Some(declaration) = self.active_declaration(pack_id)? else {
            return Err(SurfaceApiError::PackUnavailable);
        };
        for permission in grants.keys() {
            let declared_host = declaration
                .permissions
                .iter()
                .any(|declared| declared == permission);
            if !declared_host || !is_grantable_host_permission(permission) {
                return Err(SurfaceApiError::InvalidRequest(
                    SurfaceInvalidRequest::Permission,
                ));
            }
        }
        self.grants
            .apply(pack_id, grants)
            .map_err(SurfaceApiError::Failed)?;
        self.permissions_payload(pack_id, &declaration.permissions)
    }

    pub async fn tools(
        &self,
        pack_id: &str,
        locale: &str,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
    ) -> Result<Vec<SurfaceToolInfo>, SurfaceApiError> {
        self.require_surface_permission(pack_id, "tools.call")?;
        self.host
            .surface_tools(pack_id, locale, user_code, workspace_code)
            .await
            .map_err(SurfaceApiError::Failed)
    }

    pub async fn invoke(
        &self,
        pack_id: &str,
        tool_name: &str,
        arguments: Value,
        locale: &str,
        user_code: Option<&str>,
        workspace_code: Option<&str>,
    ) -> Result<SurfaceToolExecution, SurfaceApiError> {
        self.require_surface_permission(pack_id, "tools.call")?;
        if !arguments.is_object() {
            return Err(SurfaceApiError::InvalidRequest(
                SurfaceInvalidRequest::Arguments,
            ));
        }
        let execution = match self
            .host
            .surface_invoke(
                pack_id,
                tool_name,
                arguments,
                locale,
                user_code,
                workspace_code,
            )
            .await
        {
            Ok(execution) => execution,
            Err(SurfaceToolError::NotOwned) => return Err(SurfaceApiError::SurfaceUnavailable),
            Err(SurfaceToolError::ToolNotAllowed) => return Err(SurfaceApiError::ToolNotAllowed),
            Err(SurfaceToolError::InvalidArguments(detail)) => {
                tracing::warn!(
                    pack_id,
                    tool = tool_name,
                    %detail,
                    "capability surface tool arguments failed schema validation"
                );
                return Err(SurfaceApiError::InvalidRequest(
                    SurfaceInvalidRequest::ToolArguments,
                ));
            }
            Err(SurfaceToolError::Indeterminate(detail)) => {
                tracing::warn!(
                    pack_id,
                    tool = tool_name,
                    %detail,
                    "capability surface tool outcome is indeterminate"
                );
                return Err(SurfaceApiError::Indeterminate);
            }
            Err(SurfaceToolError::Failed(detail)) => return Err(SurfaceApiError::Failed(detail)),
        };
        self.events.publish_tool_completed(
            pack_id,
            &execution.tool_name,
            &execution.call_name,
            execution.ok,
        );
        Ok(execution)
    }

    pub async fn backend_call(
        &self,
        pack_id: &str,
        method: &str,
        params: Value,
        locale: &str,
    ) -> Result<Value, SurfaceApiError> {
        self.require_surface_permission(pack_id, "backend.call")?;
        let method = method.trim();
        if method.is_empty() || method.len() > 128 {
            return Err(SurfaceApiError::InvalidRequest(
                SurfaceInvalidRequest::Method,
            ));
        }
        let Some(result) = self
            .host
            .surface_backend_call(pack_id, method, params, locale)
            .await
            .map_err(SurfaceApiError::Failed)?
        else {
            return Err(SurfaceApiError::SurfaceUnavailable);
        };
        Ok(result)
    }

    pub fn asset(
        &self,
        pack_id: &str,
        asset: &str,
    ) -> Result<Option<SurfaceAsset>, SurfaceApiError> {
        self.host
            .surface_asset(pack_id, asset)
            .map_err(SurfaceApiError::Failed)
    }

    pub fn iframe_bundle(
        &self,
        pack_id: &str,
        surface_id: &str,
    ) -> Result<Option<SurfaceIframeBundle>, SurfaceApiError> {
        self.host
            .surface_iframe_bundle(pack_id, surface_id)
            .map_err(SurfaceApiError::Failed)
    }
}
