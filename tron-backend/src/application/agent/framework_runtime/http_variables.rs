//! Scoped variable resolution for declarative HTTP tools and WASM HTTP hostcalls.
//!
//! The Tier 1 `HttpVariableProvider` contract is shared by the in-process
//! `http_tools` factory and the WASI guest `host.http` credential binding. Both
//! resolve a provider from `RunContext.extensions` first and from the factory's
//! default second; Tron installs the same implementation in both places.
//!
//! Scope safety: the provider only serves variables that the run already
//! resolved from `VariableService` for its authorized execution workspace
//! (`AgentRunContext.variables`). It never accepts a workspace code from the
//! model or a remote capability package and never searches other workspaces.
//! Values are re-read from the scoped `VariableService` snapshot, so a rotated
//! secret is used without widening the allowlist.
//!
//! Host-initiated capability surface calls (the `/tools` invoke endpoint) have
//! no `HostExecution` run snapshot. They use [`TronHttpVariableProvider::for_workspace`]
//! with the workspace scope the host already authorized for that request; the
//! manifest's `variable.use:<key>` permission remains the per-key allowlist.

use async_trait::async_trait;
use eliteforge_agent_capability_runtime::HttpVariableProvider;
use eliteforge_agent_core as fw;
use eliteforge_agent_external_account::SecretValue;

use super::model::HostExecution;
use crate::application::variable::VariableService;

/// Tron's `HttpVariableProvider`: resolve only variables visible to the
/// current run, from the run-scoped VariableService view.
pub(crate) struct TronHttpVariableProvider {
    variables: VariableService,
    /// Explicit workspace scope for host-initiated surface calls. `None` means
    /// the provider requires a `HostExecution` run snapshot (agent runs).
    surface_scope: Option<String>,
}

impl TronHttpVariableProvider {
    pub(crate) fn new(variables: VariableService) -> Self {
        Self {
            variables,
            surface_scope: None,
        }
    }

    /// Provider for host-initiated surface calls: there is no agent run
    /// snapshot, so the server-authorized workspace scope is captured up
    /// front. An empty scope resolves platform variables only.
    pub(crate) fn for_workspace(
        variables: VariableService,
        workspace_code: impl Into<String>,
    ) -> Self {
        Self {
            variables,
            surface_scope: Some(workspace_code.into()),
        }
    }
}

#[async_trait]
impl HttpVariableProvider for TronHttpVariableProvider {
    async fn resolve_variable(
        &self,
        variable: &str,
        run: &fw::RunContext,
    ) -> Result<SecretValue, String> {
        let variable = variable.trim();
        if variable.is_empty() {
            return Err("variable key is empty".into());
        }
        let (allowed, scope) = match HostExecution::from_extensions(&run.extensions) {
            Ok(execution) => {
                let context = execution.state.lock().await.context.clone();
                // The effective run snapshot is the authority for which
                // variables this run may read (workspace override + platform,
                // exactly what the model and other Tron tools may see).
                let allowed = context
                    .variables
                    .iter()
                    .map(|visible| visible.key.clone())
                    .collect::<std::collections::BTreeSet<_>>();
                // Use the same scope the run's variable snapshot was built
                // from: `execution_scope.workspace_code` overrides
                // `workspace_code` for platform-scoped runs with an execution
                // override.
                (
                    Some(allowed),
                    context.execution_workspace_code().trim().to_owned(),
                )
            }
            Err(_) => match self.surface_scope.as_deref() {
                Some(scope) => (None, scope.trim().to_owned()),
                None => {
                    return Err("HTTP variable resolution requires a Tron run scope".to_string());
                }
            },
        };
        if let Some(allowed) = allowed.as_ref() {
            if !allowed.contains(variable) {
                return Err(format!(
                    "variable `{variable}` is not available in this run's scope"
                ));
            }
        }
        let values = if scope.is_empty() {
            self.variables.platform_runtime_variables()
        } else {
            self.variables.runtime_variables(&scope)
        }
        .map_err(|_| "variable store is unavailable".to_string())?;
        values
            .into_iter()
            .find(|entry| entry.key == variable)
            .map(|entry| SecretValue::new(entry.value))
            .ok_or_else(|| format!("variable `{variable}` is not available in this run's scope"))
    }
}
