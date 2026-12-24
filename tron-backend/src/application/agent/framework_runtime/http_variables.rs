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
}

impl TronHttpVariableProvider {
    pub(crate) fn new(variables: VariableService) -> Self {
        Self { variables }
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
        let execution = HostExecution::from_extensions(&run.extensions)
            .map_err(|_| "HTTP variable resolution requires a Tron run scope".to_string())?;
        let context = execution.state.lock().await.context.clone();
        // The effective run snapshot is the authority for which variables this
        // run may read (workspace override + platform, exactly what the model
        // and other Tron tools may see). A request for anything else is denied.
        if !context
            .variables
            .iter()
            .any(|visible| visible.key == variable)
        {
            return Err(format!(
                "variable `{variable}` is not available in this run's scope"
            ));
        }
        // Use the same scope the run's variable snapshot was built from:
        // `execution_scope.workspace_code` overrides `workspace_code` for
        // platform-scoped runs with an execution override. Reading the raw
        // `workspace_code` here would look in the wrong workspace.
        let scope = context.execution_workspace_code().trim().to_owned();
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
