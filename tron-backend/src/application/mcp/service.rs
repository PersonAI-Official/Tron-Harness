mod auth_provider;
mod diagnostics;
mod gateway;
mod oauth;
mod pack;
mod runtime;
mod validation;

pub use oauth::{
    McpOAuthAuthorizeView, McpOAuthDiscoverySummary, McpOAuthDisconnectView, McpOAuthStatusView,
};
pub(crate) use runtime::{McpRuntimeEventIdentity, RuntimeMcpWarning, SurfaceMcpInvokeError};

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};

use eliteforge_agent_official_plugin_tools_mcp::McpClient;
use reqwest::Client;

use crate::{
    application::variable::VariableService,
    application::workspace::WorkspaceService,
    domain::{
        mcp::{
            CreatePlatformMcpServerCommand, McpDeleteResult, McpElicitationMode, McpError,
            McpHealthStatus, McpServerTransportKind, PlatformMcpGatewayConfig,
            PlatformMcpServerListQuery, PlatformMcpServerRecord, UpdatePlatformMcpServerCommand,
            VerifyPlatformMcpServerCommand, VerifyPlatformMcpServerDraftCommand,
            WorkspaceEffectiveMcpServerRecord, WorkspaceMcpServerListQuery,
            WorkspaceMcpServerPolicy, WorkspaceMcpServerSource, normalize_mcp_server_code,
            validate_mcp_server_name,
        },
        variable::VariableCatalogQuery,
        workspace::{WorkspaceDetail, WorkspaceStatus},
    },
    shared::time::current_timestamp,
};

pub trait McpRepository: Send {
    fn get_gateway_config(&mut self) -> Result<Option<PlatformMcpGatewayConfig>, McpError>;
    fn upsert_gateway_config(&mut self, config: &PlatformMcpGatewayConfig) -> Result<(), McpError>;
    fn list_platform_servers(&mut self) -> Result<Vec<PlatformMcpServerRecord>, McpError>;
    fn get_platform_server(
        &mut self,
        server_code: &str,
    ) -> Result<Option<PlatformMcpServerRecord>, McpError>;
    fn upsert_platform_server(&mut self, server: &PlatformMcpServerRecord) -> Result<(), McpError>;
    fn delete_platform_server(&mut self, server_code: &str) -> Result<bool, McpError>;
    fn list_workspace_server_policies(
        &mut self,
        workspace_code: Option<&str>,
    ) -> Result<Vec<WorkspaceMcpServerPolicy>, McpError>;
    fn upsert_workspace_server_policy(
        &mut self,
        policy: &WorkspaceMcpServerPolicy,
    ) -> Result<(), McpError>;
    fn delete_workspace_server_policy(
        &mut self,
        workspace_code: &str,
        server_code: &str,
    ) -> Result<bool, McpError>;
}

#[derive(Clone)]
pub struct McpService {
    repository: Arc<Mutex<Box<dyn McpRepository>>>,
    capabilities: Arc<std::sync::OnceLock<crate::application::capability::CapabilityResources>>,
    external_accounts: Arc<
        std::sync::OnceLock<Arc<crate::application::external_account::ExternalAccountService>>,
    >,
    elicitation: Arc<crate::application::mcp::McpElicitationHub>,
    cipher: Arc<dyn crate::application::variable::VariableCipher>,
    workspaces: WorkspaceService,
    variables: VariableService,
    #[allow(dead_code)]
    http_client: Client,
    /// Application-bound notice sink (PersonAI notice center). Bound from
    /// `app.rs` after the PersonAI service exists; absent in embedded/test
    /// hosts, where notices are only logged.
    notifications: Arc<std::sync::OnceLock<Arc<dyn McpNotificationSink>>>,
    /// Profile owner used by background flows (OAuth callback, pack enable)
    /// when the caller has no request user context. Bound from `app.rs`.
    default_owner: Arc<std::sync::OnceLock<String>>,
    /// Live MCP clients materialized by agent runs, used to cancel and close
    /// transports immediately when a server is disabled or deleted.
    runtime_clients: Arc<Mutex<HashMap<String, Vec<Weak<McpClient>>>>>,
}

/// Notice pushed by an MCP background flow (after an OAuth callback or a
/// capability-pack enable). Kept independent from the PersonAI service so MCP
/// does not depend on the assistant application layer directly.
#[derive(Debug, Clone)]
pub struct McpNotification {
    pub dedup_key: String,
    pub title: String,
    pub body: String,
    pub category: String,
    pub target: serde_json::Value,
}

/// Sink used by [`McpService`] to deliver platform notices.
pub trait McpNotificationSink: Send + Sync {
    fn notify(&self, notification: McpNotification) -> Result<(), String>;

    /// Retire prior notices matching a dedup-key prefix (for example when a
    /// server becomes ready again). Best effort.
    fn resolve_by_prefix(&self, prefix: &str) -> Result<(), String> {
        let _ = prefix;
        Ok(())
    }
}

impl McpService {
    pub fn new(
        repository: impl McpRepository + 'static,
        workspaces: WorkspaceService,
        variables: VariableService,
        http_client: Client,
    ) -> Self {
        let cipher = variables.cipher();
        Self {
            repository: Arc::new(Mutex::new(Box::new(repository))),
            capabilities: Default::default(),
            external_accounts: Default::default(),
            elicitation: Default::default(),
            cipher,
            workspaces,
            variables,
            http_client,
            notifications: Default::default(),
            default_owner: Default::default(),
            runtime_clients: Default::default(),
        }
    }

    /// Bind the external-account service used by MCP OAuth (discovery,
    /// authorization sessions, encrypted credentials and refresh).
    pub fn bind_external_accounts(
        &self,
        service: Arc<crate::application::external_account::ExternalAccountService>,
    ) {
        let _ = self.external_accounts.set(service);
    }

    /// Shared pending in-flight elicitation table (also used by the chat HTTP
    /// adapter that lists and answers elicitation prompts).
    pub fn elicitation_hub(&self) -> Arc<crate::application::mcp::McpElicitationHub> {
        self.elicitation.clone()
    }

    pub fn bind_capabilities(
        &self,
        resources: crate::application::capability::CapabilityResources,
    ) {
        let _ = self.capabilities.set(resources);
    }

    /// Bind the application shell's notification sink (PersonAI notice center).
    pub fn bind_notifications(&self, sink: Arc<dyn McpNotificationSink>) {
        let _ = self.notifications.set(sink);
    }

    /// Bind the profile owner that background flows use when no explicit
    /// `user_code` is available (single-profile local mode).
    pub fn bind_default_user_code(&self, user_code: String) {
        let _ = self.default_owner.set(user_code);
    }
    pub fn capability_resource(
        &self,
        code: &str,
    ) -> Option<crate::application::capability::CapabilityResource> {
        self.capabilities
            .get()?
            .resource(
                crate::application::capability::CapabilityResourceKind::Mcp,
                code,
            )
            .ok()
            .flatten()
    }
    pub fn capability_available(&self, code: &str) -> bool {
        self.capabilities
            .get()
            .is_none_or(|c| {
                c.available(
                    crate::application::capability::CapabilityResourceKind::Mcp,
                    code,
                )
            })
    }
    pub(crate) fn register_pack_contributions(
        &self,
        declarations: &[(
            eliteforge_agent_capability_runtime::McpDeclaration,
            bool,
            std::path::PathBuf,
            String,
        )],
    ) -> Result<(), McpError> {
        if declarations.is_empty() {
            return Ok(());
        }
        let mut repository = self.repository.lock().unwrap();
        let mut existing = repository
            .list_platform_servers()?
            .into_iter()
            .map(|server| (server.server_code.clone(), server))
            .collect::<std::collections::BTreeMap<_, _>>();
        for (declaration, enabled, directory, pack_id) in declarations {
            if let Some(server) = existing.get(&declaration.id) {
                if let Some(updated) =
                    self.reconciled_pack_entrypoint(server, declaration, directory, pack_id)
                {
                    repository.upsert_platform_server(&updated)?;
                    existing.insert(declaration.id.clone(), updated);
                }
                continue;
            }
            let (transport_kind, url, command, args) = match &declaration.transport {
                eliteforge_agent_capability_runtime::McpDeclarationTransport::Http { url } => (
                    McpServerTransportKind::StreamableHttp,
                    url.clone(),
                    String::new(),
                    vec![],
                ),
                eliteforge_agent_capability_runtime::McpDeclarationTransport::Stdio {
                    program,
                    args,
                } => (
                    McpServerTransportKind::Stdio,
                    String::new(),
                    program.clone(),
                    args.clone(),
                ),
            };
            let (auth_kind, auth_payload) = pack::pack_auth_projection(declaration);
            let now = current_timestamp();
            let server = PlatformMcpServerRecord {
                server_code: declaration.id.clone(),
                name: declaration.id.clone(),
                description: None,
                transport_kind,
                url,
                command,
                args,
                auth_kind,
                auth_payload,
                headers: Default::default(),
                headers_variable_refs: Default::default(),
                env_variable_refs: Default::default(),
                env_passthrough_refs: vec![],
                working_directory: Some(directory.display().to_string()),
                fallback_url: declaration.fallback_url.clone(),
                elicitation_mode: pack::pack_elicitation_mode(declaration),
                skills_enabled: declaration
                    .skills
                    .as_ref()
                    .map(|skills| skills.enabled)
                    .unwrap_or(true),
                mcp_protocol_version: None,
                discovered_skills_preview: None,
                enabled: *enabled,
                last_health_status: McpHealthStatus::NeverChecked,
                last_health_message: None,
                last_health_checked_at: None,
                created_at: now.clone(),
                updated_at: now,
            };
            repository.upsert_platform_server(&server)?;
            existing.insert(declaration.id.clone(), server);
        }
        Ok(())
    }
    pub fn list_platform_servers(
        &self,
        query: PlatformMcpServerListQuery,
    ) -> Result<Vec<PlatformMcpServerRecord>, McpError> {
        let search = validation::normalized_search(query.search);
        let status = query.status;
        let mut records = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()?;
        for record in &mut records {
            record.enabled &= self.capability_available(&record.server_code);
        }
        records.retain(|record| {
            validation::matches_platform_status(record, status)
                && search
                    .as_deref()
                    .map(|term| validation::matches_platform_search(record, term))
                    .unwrap_or(true)
        });
        Ok(records)
    }

    pub fn get_platform_server(
        &self,
        server_code: &str,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let normalized_server_code = normalize_mcp_server_code(server_code)?;
        self.repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .get_platform_server(&normalized_server_code)?
            .ok_or(McpError::ServerNotFound)
    }

    pub fn create_platform_server(
        &self,
        command: CreatePlatformMcpServerCommand,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let record = self.build_server_record(command, true)?;
        let mut repository = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned");
        if repository
            .get_platform_server(&record.server_code)?
            .is_some()
        {
            return Err(McpError::DuplicateServerCode);
        }
        repository.upsert_platform_server(&record)?;
        Ok(record)
    }

    pub fn update_platform_server(
        &self,
        server_code: &str,
        command: UpdatePlatformMcpServerCommand,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let normalized_server_code = normalize_mcp_server_code(server_code)?;
        let mut repository = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned");
        let current = repository
            .get_platform_server(&normalized_server_code)?
            .ok_or(McpError::ServerNotFound)?;
        let updated = self.build_server_record_from_update(current, command)?;
        repository.upsert_platform_server(&updated)?;
        Ok(updated)
    }

    pub fn enable_platform_server(
        &self,
        server_code: &str,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        self.set_platform_server_enabled(server_code, true)
    }

    pub fn disable_platform_server(
        &self,
        server_code: &str,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        self.set_platform_server_enabled(server_code, false)
    }

    pub(crate) fn register_runtime_client(&self, server_code: &str, client: Weak<McpClient>) {
        let mut clients = self
            .runtime_clients
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        clients.retain(|_, entries| {
            entries.retain(|entry| entry.strong_count() > 0);
            !entries.is_empty()
        });
        clients
            .entry(server_code.trim().to_string())
            .or_default()
            .push(client);
    }

    fn release_runtime_clients(&self, server_code: &str) {
        let clients: Vec<McpClient> = {
            let mut registry = self
                .runtime_clients
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            registry
                .remove(server_code)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|client| client.upgrade().map(|client| (*client).clone()))
                .collect()
        };
        for client in &clients {
            client.cancel();
        }
        if clients.is_empty() {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        for client in clients {
            runtime.spawn(async move {
                let _ = client.close().await;
            });
        }
    }

    pub async fn refresh_platform_server_health(
        &self,
        server_code: &str,
        user_code: Option<&str>,
        locale: &str,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        self.verify_platform_server(
            server_code,
            VerifyPlatformMcpServerCommand {
                workspace_code: None,
                definition: None,
            },
            user_code,
            locale,
        )
        .await
    }

    pub async fn verify_platform_server_draft(
        &self,
        command: VerifyPlatformMcpServerDraftCommand,
        user_code: Option<&str>,
        locale: &str,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let definition = self.build_server_record(command.definition, false)?;
        let verified = Box::pin(self.verify_server_definition(
            &definition,
            command.workspace_code.as_deref(),
            user_code,
            locale,
        ))
        .await?;
        if verified.last_health_status == McpHealthStatus::Healthy {
            Ok(verified)
        } else {
            Err(McpError::VerificationFailed(
                verified
                    .last_health_message
                    .clone()
                    .unwrap_or_else(|| "unknown verification failure".to_string()),
            ))
        }
    }

    pub async fn verify_platform_server(
        &self,
        server_code: &str,
        command: VerifyPlatformMcpServerCommand,
        user_code: Option<&str>,
        locale: &str,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let normalized_server_code = normalize_mcp_server_code(server_code)?;
        let current = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .get_platform_server(&normalized_server_code)?
            .ok_or(McpError::ServerNotFound)?;
        let should_persist = command.definition.is_none();
        let target = if let Some(definition) = command.definition {
            self.build_server_record_from_update(current, definition)?
        } else {
            current
        };
        let verified = Box::pin(self.verify_server_definition(
            &target,
            command.workspace_code.as_deref(),
            user_code,
            locale,
        ))
        .await?;
        if should_persist {
            self.repository
                .lock()
                .expect("MCP repository mutex poisoned")
                .upsert_platform_server(&verified)?;
        }
        if verified.last_health_status == McpHealthStatus::Healthy {
            if should_persist {
                // Manual Verify / refresh succeeded: retire the stale readiness
                // guide and health-failure notices for this server, matching
                // the automatic probe cleanup.
                self.clear_health_notifications(&verified.server_code);
            }
            Ok(verified)
        } else {
            Err(McpError::VerificationFailed(
                verified
                    .last_health_message
                    .clone()
                    .unwrap_or_else(|| "unknown verification failure".to_string()),
            ))
        }
    }

    pub fn delete_platform_server(&self, server_code: &str) -> Result<McpDeleteResult, McpError> {
        let normalized_server_code = normalize_mcp_server_code(server_code)?;
        let current = self.get_platform_server(&normalized_server_code)?;
        if current.enabled {
            self.set_platform_server_enabled(&normalized_server_code, false)?;
        }
        self.release_runtime_clients(&normalized_server_code);
        let deleted = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .delete_platform_server(&normalized_server_code)?;
        if !deleted {
            return Err(McpError::ServerNotFound);
        }
        Ok(McpDeleteResult {
            server_code: normalized_server_code,
            deleted,
        })
    }

    pub fn list_workspace_effective_servers(
        &self,
        workspace_code: &str,
        query: WorkspaceMcpServerListQuery,
    ) -> Result<Vec<WorkspaceEffectiveMcpServerRecord>, McpError> {
        self.ensure_active_workspace(workspace_code)?;
        let search = validation::normalized_search(query.search);
        let records = self.resolve_workspace_effective_servers(workspace_code)?;
        Ok(records
            .into_iter()
            .filter(|record| {
                search
                    .as_deref()
                    .map(|term| validation::matches_workspace_search(record, term))
                    .unwrap_or(true)
            })
            .collect())
    }

    pub fn disable_workspace_server(
        &self,
        workspace_code: &str,
        server_code: &str,
    ) -> Result<WorkspaceEffectiveMcpServerRecord, McpError> {
        self.ensure_active_workspace(workspace_code)?;
        let normalized_server_code = normalize_mcp_server_code(server_code)?;
        let current = self.get_platform_server(&normalized_server_code)?;
        if current.enabled {
            let now = current_timestamp();
            let policy = WorkspaceMcpServerPolicy {
                workspace_code: workspace_code.trim().to_string(),
                server_code: normalized_server_code.clone(),
                enabled: false,
                created_at: now.clone(),
                updated_at: now,
            };
            self.repository
                .lock()
                .expect("MCP repository mutex poisoned")
                .upsert_workspace_server_policy(&policy)?;
        }
        self.workspace_effective_server(workspace_code, &normalized_server_code)
    }

    pub fn enable_workspace_server(
        &self,
        workspace_code: &str,
        server_code: &str,
    ) -> Result<WorkspaceEffectiveMcpServerRecord, McpError> {
        self.ensure_active_workspace(workspace_code)?;
        let normalized_server_code = normalize_mcp_server_code(server_code)?;
        let current = self.get_platform_server(&normalized_server_code)?;
        if !current.enabled {
            return Err(McpError::EffectiveEnableDenied);
        }
        self.repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .delete_workspace_server_policy(workspace_code.trim(), &normalized_server_code)?;
        self.workspace_effective_server(workspace_code, &normalized_server_code)
    }

    fn build_server_record(
        &self,
        command: CreatePlatformMcpServerCommand,
        enabled: bool,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let validated =
            validation::validate_transport_definition(validation::TransportDefinitionInput {
                transport_kind: command.transport_kind,
                url: command.url,
                auth_kind: command.auth_kind,
                auth_payload: command.auth_payload,
                headers: command.headers,
                headers_variable_refs: command.headers_variable_refs,
                command: command.command,
                args: command.args,
                env_variable_refs: command.env_variable_refs,
                env_passthrough_refs: command.env_passthrough_refs,
                working_directory: command.working_directory,
                fallback_url: command.fallback_url,
                elicitation_mode: command.elicitation_mode,
                skills_enabled: command.skills_enabled,
            })?;
        let now = current_timestamp();
        Ok(PlatformMcpServerRecord {
            server_code: normalize_mcp_server_code(&command.server_code)?,
            name: validate_mcp_server_name(&command.name)?,
            description: validation::optional_trimmed(command.description),
            transport_kind: validated.transport_kind,
            url: validated.url,
            auth_kind: validated.auth_kind,
            auth_payload: validated.auth_payload,
            headers: validated.headers,
            headers_variable_refs: validated.headers_variable_refs,
            command: validated.command,
            args: validated.args,
            env_variable_refs: validated.env_variable_refs,
            env_passthrough_refs: validated.env_passthrough_refs,
            working_directory: validated.working_directory,
            fallback_url: validated.fallback_url,
            elicitation_mode: validated.elicitation_mode,
            skills_enabled: validated.skills_enabled,
            mcp_protocol_version: None,
            discovered_skills_preview: None,
            enabled,
            last_health_status: McpHealthStatus::NeverChecked,
            last_health_message: None,
            last_health_checked_at: None,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    fn build_server_record_from_update(
        &self,
        current: PlatformMcpServerRecord,
        command: UpdatePlatformMcpServerCommand,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let validated =
            validation::validate_transport_definition(validation::TransportDefinitionInput {
                transport_kind: command.transport_kind,
                url: command.url,
                auth_kind: command.auth_kind,
                auth_payload: command.auth_payload,
                headers: command.headers,
                headers_variable_refs: command.headers_variable_refs,
                command: command.command,
                args: command.args,
                env_variable_refs: command.env_variable_refs,
                env_passthrough_refs: command.env_passthrough_refs,
                working_directory: command.working_directory,
                fallback_url: command.fallback_url,
                elicitation_mode: command.elicitation_mode,
                skills_enabled: command.skills_enabled,
            })?;
        // A reachable endpoint keeps its cached discovery: protocol version and
        // the skills preview only become stale when the URL/transport/command
        // changes or skills are switched off. Never tie this to OAuth state.
        let endpoint_unchanged = current.url == validated.url
            && current.transport_kind == validated.transport_kind
            && current.command == validated.command
            && current.args == validated.args;
        // Server-managed MCP OAuth state (discovered provider contract,
        // encrypted client secret envelope and preconfigured client config) is
        // not editable from the UI. An edit request only carries
        // caller-controlled fields, so preserve those server-managed fields
        // while the auth kind and URL stay the same.
        let mut preserved_fields = if current.url == validated.url {
            preserved_mcp_oauth_fields(
                current.auth_kind,
                validated.auth_kind,
                current.auth_payload.as_ref(),
                validated.auth_payload.as_ref(),
            )
        } else {
            None
        };
        // Defense in depth: a legacy row could still hold a plaintext client
        // secret in its `oauth` subtree; scrub before writing it back.
        if let Some(fields) = preserved_fields.as_mut()
            && let Some(oauth) = fields.get_mut("oauth")
        {
            self.scrub_stored_oauth_secret(&current.server_code, oauth);
        }
        let auth_payload = match validated.auth_payload {
            Some(mut payload) => {
                if let Some(fields) = preserved_fields
                    && let Some(object) = payload.as_object_mut()
                {
                    for (key, value) in fields {
                        object.entry(key).or_insert(value);
                    }
                }
                Some(payload)
            }
            payload => payload,
        };
        Ok(PlatformMcpServerRecord {
            server_code: current.server_code,
            name: validate_mcp_server_name(&command.name)?,
            description: validation::optional_trimmed(command.description),
            transport_kind: validated.transport_kind,
            url: validated.url,
            auth_kind: validated.auth_kind,
            auth_payload,
            headers: validated.headers,
            headers_variable_refs: validated.headers_variable_refs,
            command: validated.command,
            args: validated.args,
            env_variable_refs: validated.env_variable_refs,
            env_passthrough_refs: validated.env_passthrough_refs,
            working_directory: validated.working_directory,
            fallback_url: validated.fallback_url,
            elicitation_mode: validated.elicitation_mode,
            skills_enabled: validated.skills_enabled,
            mcp_protocol_version: if endpoint_unchanged {
                current.mcp_protocol_version
            } else {
                None
            },
            discovered_skills_preview: if endpoint_unchanged && validated.skills_enabled {
                current.discovered_skills_preview
            } else {
                None
            },
            enabled: current.enabled,
            last_health_status: current.last_health_status,
            last_health_message: current.last_health_message,
            last_health_checked_at: current.last_health_checked_at,
            created_at: current.created_at,
            updated_at: current_timestamp(),
        })
    }

    async fn verify_server_definition(
        &self,
        server: &PlatformMcpServerRecord,
        workspace_code: Option<&str>,
        user_code: Option<&str>,
        locale: &str,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        // Readiness is not a health problem: when the account or scopes are not
        // ready, report the precise local reason and leave last_health_status
        // untouched instead of overwriting it with UNHEALTHY.
        let readiness = self
            .evaluate_auth_readiness(server, user_code, workspace_code, locale)
            .await;
        if !readiness.ready {
            return Err(McpError::VerificationFailed(
                readiness.message.unwrap_or_else(|| {
                    tron_i18n::t!("tron.mcp.readiness.not_ready", locale = locale).into_owned()
                }),
            ));
        }
        let checked_at = current_timestamp();
        let outcome = self
            .verify_connection(server, workspace_code, user_code, locale)
            .await;
        let (status, message, protocol_version, skills_preview) = match outcome {
            Ok(discovery) => (
                McpHealthStatus::Healthy,
                None,
                discovery.protocol_version,
                discovery.skills_preview,
            ),
            Err(message) => (McpHealthStatus::Unhealthy, Some(message), None, None),
        };

        let updated = PlatformMcpServerRecord {
            last_health_status: status,
            last_health_message: message.clone(),
            last_health_checked_at: Some(checked_at),
            mcp_protocol_version: protocol_version,
            discovered_skills_preview: skills_preview,
            updated_at: current_timestamp(),
            ..server.clone()
        };

        Ok(updated)
    }

    fn resolve_workspace_variable_values(
        &self,
        workspace_code: &str,
    ) -> Result<HashMap<String, String>, McpError> {
        let variables = self
            .variables
            .list_variables(workspace_code, VariableCatalogQuery { search: None })
            .map_err(validation::map_variable_error)?;
        Ok(variables
            .into_iter()
            .map(|record| (record.key, record.value))
            .collect())
    }

    fn set_platform_server_enabled(
        &self,
        server_code: &str,
        enabled: bool,
    ) -> Result<PlatformMcpServerRecord, McpError> {
        let normalized_server_code = normalize_mcp_server_code(server_code)?;
        if enabled && !self.capability_available(&normalized_server_code) {
            return Err(McpError::RuntimeDiscoveryFailed(
                "owning capability pack is disabled".into(),
            ));
        }
        let mut repository = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned");
        let current = repository
            .get_platform_server(&normalized_server_code)?
            .ok_or(McpError::ServerNotFound)?;
        let updated = PlatformMcpServerRecord {
            enabled,
            updated_at: current_timestamp(),
            ..current
        };
        repository.upsert_platform_server(&updated)?;
        drop(repository);
        if !enabled {
            self.release_runtime_clients(&normalized_server_code);
        }
        Ok(updated)
    }

    fn ensure_active_workspace(&self, workspace_code: &str) -> Result<WorkspaceDetail, McpError> {
        let code = workspace_code.trim();
        if code.is_empty() {
            return Err(McpError::WorkspaceRequired);
        }
        let workspace = self
            .workspaces
            .get_workspace(code)
            .map_err(validation::map_workspace_error)?;
        if workspace.status != WorkspaceStatus::Active {
            return Err(McpError::InvalidWorkspace);
        }
        Ok(workspace)
    }

    fn resolve_workspace_effective_servers(
        &self,
        workspace_code: &str,
    ) -> Result<Vec<WorkspaceEffectiveMcpServerRecord>, McpError> {
        let servers = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_platform_servers()?;
        let policies = self
            .repository
            .lock()
            .expect("MCP repository mutex poisoned")
            .list_workspace_server_policies(Some(workspace_code.trim()))?;
        let policies_by_server: HashMap<_, _> = policies
            .into_iter()
            .map(|policy| (policy.server_code.clone(), policy))
            .collect();

        Ok(servers
            .into_iter()
            .map(|server| {
                let override_policy = policies_by_server.get(&server.server_code);
                let workspace_override_disabled = override_policy
                    .map(|policy| !policy.enabled)
                    .unwrap_or(false);
                let effective_enabled = server.enabled
                    && !workspace_override_disabled
                    && self.capability_available(&server.server_code);
                WorkspaceEffectiveMcpServerRecord {
                    server_code: server.server_code,
                    name: server.name,
                    description: server.description,
                    enabled: effective_enabled,
                    platform_enabled: server.enabled,
                    effective_enabled,
                    source: WorkspaceMcpServerSource::Platform,
                    workspace_override_disabled,
                    last_health_status: server.last_health_status,
                    last_health_message: server.last_health_message,
                    last_health_checked_at: server.last_health_checked_at,
                    updated_at: override_policy
                        .map(|policy| policy.updated_at.clone())
                        .unwrap_or(server.updated_at),
                }
            })
            .collect())
    }

    fn workspace_effective_server(
        &self,
        workspace_code: &str,
        server_code: &str,
    ) -> Result<WorkspaceEffectiveMcpServerRecord, McpError> {
        self.resolve_workspace_effective_servers(workspace_code)?
            .into_iter()
            .find(|record| record.server_code == server_code)
            .ok_or(McpError::ServerNotFound)
    }
}

fn preserved_mcp_oauth_fields(
    current_kind: crate::domain::mcp::McpServerAuthKind,
    next_kind: crate::domain::mcp::McpServerAuthKind,
    current_payload: Option<&serde_json::Value>,
    next_payload: Option<&serde_json::Value>,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    use crate::domain::mcp::McpServerAuthKind;
    if current_kind != McpServerAuthKind::McpOAuth || next_kind != McpServerAuthKind::McpOAuth {
        return None;
    }
    let current = current_payload?.as_object()?;
    let next = next_payload.and_then(serde_json::Value::as_object);
    let mut preserved = serde_json::Map::new();
    for key in [
        "oauth",
        "clientIdMetadataDocument",
        "preconfiguredClientId",
        "preconfiguredClientSecretRef",
    ] {
        if next.is_some_and(|payload| payload.contains_key(key)) {
            continue;
        }
        if let Some(value) = current.get(key) {
            preserved.insert(key.into(), value.clone());
        }
    }
    if preserved.is_empty() {
        return None;
    }
    Some(preserved)
}
