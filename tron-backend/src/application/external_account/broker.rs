//! Run-scoped bridge between the Framework Host API and the account service.
//!
//! The host creates one broker per Agent run with the identity it captured
//! from the run context, so no lookup through the Framework's extension map
//! is needed when a package asks for a credential.

use std::sync::Arc;

use async_trait::async_trait;
use eliteforge_agent_external_account::{
    ExternalAccountBroker, ExternalAccountError, ExternalAccountSummary, ExternalCredentialLease,
    ExternalCredentialRequest,
};

use crate::{
    application::external_account::ExternalAccountService,
    domain::external_account::{ExternalAccountServiceError, PLATFORM_WORKSPACE_CODE},
};

pub struct HostExternalAccountBroker {
    service: Arc<ExternalAccountService>,
    user_code: Option<String>,
    workspace_code: String,
}

impl HostExternalAccountBroker {
    pub fn new(
        service: Arc<ExternalAccountService>,
        user_code: Option<String>,
        workspace_code: impl Into<String>,
    ) -> Self {
        Self {
            service,
            user_code,
            workspace_code: workspace_code.into(),
        }
    }

    /// The broker in the type the Framework resolves from run extensions.
    pub fn arc(self) -> Arc<dyn ExternalAccountBroker> {
        Arc::new(self)
    }

    fn owner(&self) -> Result<&str, ExternalAccountError> {
        self.user_code
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .ok_or(ExternalAccountError::Forbidden)
    }

    /// Runs without a workspace (PersonAI assistants) use the platform scope.
    fn workspace(&self) -> &str {
        if self.workspace_code.trim().is_empty() {
            PLATFORM_WORKSPACE_CODE
        } else {
            &self.workspace_code
        }
    }
}

impl From<ExternalAccountServiceError> for ExternalAccountError {
    fn from(error: ExternalAccountServiceError) -> Self {
        match error {
            ExternalAccountServiceError::NotConnected { account_kind } => {
                Self::NotConnected { account_kind }
            }
            ExternalAccountServiceError::InsufficientScopes {
                account_kind,
                missing_scopes,
            } => Self::InsufficientScopes {
                account_kind,
                missing_scopes,
            },
            ExternalAccountServiceError::ReauthorizationRequired {
                account_code,
                reason,
            } => Self::ReauthorizationRequired {
                account_code,
                reason,
            },
            ExternalAccountServiceError::EngineNotInstalled => Self::EngineNotInstalled,
            ExternalAccountServiceError::Forbidden => Self::Forbidden,
            ExternalAccountServiceError::Provider(message) => Self::Provider(message),
            ExternalAccountServiceError::RateLimited => Self::RateLimited,
            other => Self::Invalid(other.to_string()),
        }
    }
}

#[async_trait]
impl ExternalAccountBroker for HostExternalAccountBroker {
    async fn list_accounts(
        &self,
        _run: &eliteforge_agent_core::RunContext,
        account_kind: &str,
    ) -> Result<Vec<ExternalAccountSummary>, ExternalAccountError> {
        let owner = self.owner()?;
        self.service
            .list_account_summaries(owner, self.workspace(), account_kind)
            .await
            .map_err(ExternalAccountError::from)
    }

    async fn acquire_credential(
        &self,
        _run: &eliteforge_agent_core::RunContext,
        request: &ExternalCredentialRequest,
    ) -> Result<ExternalCredentialLease, ExternalAccountError> {
        let owner = self.owner()?;
        self.service
            .acquire_credential(owner, self.workspace(), request)
            .await
            .map_err(ExternalAccountError::from)
    }
}
