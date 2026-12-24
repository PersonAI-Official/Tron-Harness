//! Refresh a package-owned entrypoint when the package changes.
use super::{
    McpHealthStatus, McpServerTransportKind, McpService, PlatformMcpServerRecord,
    current_timestamp,
};
use crate::domain::mcp::McpServerAuthKind;
use eliteforge_agent_capability_runtime::{
    McpAuthDeclaration, McpDeclaration, McpDeclarationTransport, McpElicitationPolicy,
};
use serde_json::{Value, json};
use std::path::Path;

/// Project one manifest authentication declaration into the host record shape.
pub(super) fn pack_auth_projection(
    declaration: &McpDeclaration,
) -> (McpServerAuthKind, Option<Value>) {
    match &declaration.auth {
        None | Some(McpAuthDeclaration::None) => (McpServerAuthKind::None, None),
        Some(McpAuthDeclaration::BearerStatic) => (McpServerAuthKind::BearerStatic, None),
        Some(McpAuthDeclaration::ExternalAccount {
            account_kind,
            scopes,
        }) => (
            McpServerAuthKind::ExternalAccount,
            Some(json!({"accountKind": account_kind, "scopes": scopes})),
        ),
        Some(McpAuthDeclaration::McpOAuth {
            scopes, client_id, ..
        }) => {
            let mut payload = json!({"scopes": scopes});
            if let Some(client_id) = client_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty())
            {
                payload["preconfiguredClientId"] = json!(client_id);
            }
            (McpServerAuthKind::McpOAuth, Some(payload))
        }
    }
}

pub(super) fn pack_elicitation_mode(declaration: &McpDeclaration) -> super::McpElicitationMode {
    match declaration.elicitation.unwrap_or(McpElicitationPolicy::Auto) {
        McpElicitationPolicy::Auto => super::McpElicitationMode::Auto,
        McpElicitationPolicy::Disabled => super::McpElicitationMode::Disabled,
        McpElicitationPolicy::FallbackOnHeadless => super::McpElicitationMode::FallbackOnHeadless,
    }
}

impl McpService {
    /// Keep a package-owned server aligned with its current manifest declaration.
    ///
    /// Enablement, credentials, environment and user labels are preserved.
    /// Commands that no longer point inside the package are treated as explicit
    /// user overrides and are never rewritten.
    pub(super) fn reconciled_pack_entrypoint(
        &self,
        server: &PlatformMcpServerRecord,
        declaration: &McpDeclaration,
        directory: &Path,
        pack_id: &str,
    ) -> Option<PlatformMcpServerRecord> {
        let owner = self.capability_resource(&declaration.id)?;
        if owner.pack_id != pack_id {
            return None;
        }
        let (transport_kind, url, command, args) = match &declaration.transport {
            McpDeclarationTransport::Stdio { program, args } => (
                McpServerTransportKind::Stdio,
                String::new(),
                program.clone(),
                args.clone(),
            ),
            McpDeclarationTransport::Http { url } => (
                McpServerTransportKind::StreamableHttp,
                url.clone(),
                String::new(),
                vec![],
            ),
        };
        if transport_kind == McpServerTransportKind::Stdio
            && !Path::new(&command).starts_with(directory)
        {
            return None;
        }
        if server.transport_kind == McpServerTransportKind::Stdio {
            let previous = Path::new(server.working_directory.as_deref()?);
            if !Path::new(&server.command).starts_with(previous) {
                return None;
            }
        }
        let working_directory = Some(directory.display().to_string());
        let (auth_kind, declared_payload) = pack_auth_projection(declaration);
        // Server-managed discovery state survives a manifest reconcile only
        // while the server stays an MCP OAuth server on the same URL.
        let auth_payload = match (server.auth_kind, auth_kind) {
            (McpServerAuthKind::McpOAuth, McpServerAuthKind::McpOAuth)
                if server.url == url =>
            {
                let mut payload = declared_payload.unwrap_or_else(|| json!({}));
                if let Some(object) = payload.as_object_mut()
                    && let Some(mut oauth) = server
                        .auth_payload
                        .as_ref()
                        .and_then(|payload| payload.get("oauth"))
                        .cloned()
                {
                    self.scrub_stored_oauth_secret(&server.server_code, &mut oauth);
                    object.insert("oauth".into(), oauth);
                }
                Some(payload)
            }
            (_, McpServerAuthKind::BearerStatic) => None,
            (_, _) => declared_payload,
        };
        let elicitation_mode = pack_elicitation_mode(declaration);
        let skills_enabled = declaration
            .skills
            .as_ref()
            .map(|skills| skills.enabled)
            .unwrap_or(true);
        let fallback_url = declaration.fallback_url.clone();
        let changed = server.transport_kind != transport_kind
            || server.url != url
            || server.command != command
            || server.args != args
            || server.working_directory != working_directory
            || server.auth_kind != auth_kind
            || server.auth_payload != auth_payload
            || server.fallback_url != fallback_url
            || server.elicitation_mode != elicitation_mode
            || server.skills_enabled != skills_enabled;
        if !changed {
            return None;
        }
        Some(PlatformMcpServerRecord {
            transport_kind,
            url,
            command,
            args,
            working_directory,
            auth_kind,
            auth_payload,
            fallback_url,
            elicitation_mode,
            skills_enabled,
            last_health_status: McpHealthStatus::NeverChecked,
            last_health_message: None,
            last_health_checked_at: None,
            updated_at: current_timestamp(),
            ..server.clone()
        })
    }
}
