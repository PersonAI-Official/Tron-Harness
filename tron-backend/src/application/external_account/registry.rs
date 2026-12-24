//! Lazy view of the OAuth2 providers, account requirements and engines that
//! the enabled capability packs currently contribute.
//!
//! Reading manifests and the Framework registry is relatively expensive, so
//! the last snapshot is cached until the host's runtime generation or pack
//! switches change. No hook is needed in the capability queue: every pack
//! change rebuilds the runtime and bumps the generation.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use async_trait::async_trait;
use eliteforge_agent_external_account::{
    ExternalAccountRequirement, OAuth2Engine, OAuth2ProviderSpec,
};

use crate::domain::external_account::ExternalAccountServiceError;

/// An OAuth2 provider declared by one enabled pack's manifest.
#[derive(Debug, Clone)]
pub struct RegisteredProvider {
    pub pack_id: String,
    pub pack_name: String,
    pub spec: OAuth2ProviderSpec,
    /// RFC 8707 resource indicator for this provider. Pack-declared providers
    /// have none; MCP OAuth providers point at the remote MCP server URL.
    pub resource: Option<String>,
}

/// The external accounts one enabled pack may use.
#[derive(Debug, Clone)]
pub struct PackAccountRequirement {
    pub pack_id: String,
    pub pack_name: String,
    pub requirement: ExternalAccountRequirement,
}

/// One `framework.oauth2-engine` implementation registered in the Framework.
#[derive(Clone)]
pub struct RegisteredEngine {
    pub implementation_id: String,
    /// Pack that contributes the implementation, when known.
    pub pack_id: Option<String>,
    pub engine: Arc<dyn OAuth2Engine>,
}

/// Consistent view of the current runtime, read under the host's admission
/// lock.
#[derive(Default)]
pub struct ExternalAccountRuntimeSnapshot {
    pub generation: u64,
    pub packs: BTreeMap<String, bool>,
    pub providers: Vec<RegisteredProvider>,
    pub requirements: Vec<PackAccountRequirement>,
    pub engines: Vec<RegisteredEngine>,
    /// Implementation the user selected for the extension point, if any.
    pub selected_engine: Option<String>,
}

impl ExternalAccountRuntimeSnapshot {
    pub fn provider(&self, provider_id: &str) -> Option<&RegisteredProvider> {
        self.providers.iter().find(|p| p.spec.id == provider_id)
    }

    /// Framework built-in default OAuth2 engine implementation id.
    pub const DEFAULT_ENGINE_ID: &'static str = "framework.oauth2.default";

    /// Engine for a provider: the implementation of the pack that declares
    /// the provider, otherwise the implementation selected for the extension
    /// point, otherwise the Framework built-in default engine
    /// (`framework.oauth2.default`), with a legacy unique-engine fallback.
    pub fn engine_for(&self, pack_id: &str) -> Option<Arc<dyn OAuth2Engine>> {
        self.engines
            .iter()
            .find(|engine| engine.pack_id.as_deref() == Some(pack_id))
            .or_else(|| {
                let selected = self.selected_engine.as_deref()?;
                self.engines
                    .iter()
                    .find(|engine| engine.implementation_id == selected)
            })
            .or_else(|| {
                self.engines
                    .iter()
                    .find(|engine| engine.implementation_id == Self::DEFAULT_ENGINE_ID)
            })
            .or_else(|| {
                self.engines
                    .len()
                    .eq(&1)
                    .then(|| self.engines.first())
                    .flatten()
            })
            .map(|engine| engine.engine.clone())
    }

    /// Requirements of every enabled pack for one account kind.
    pub fn requirements_for<'a>(&'a self, account_kind: &str) -> Vec<&'a PackAccountRequirement> {
        self.requirements
            .iter()
            .filter(|entry| entry.requirement.account_kind == account_kind)
            .collect()
    }

    /// Union of the scopes enabled packs declared for one account kind.
    pub fn required_scopes(&self, account_kind: &str) -> BTreeSet<String> {
        self.requirements_for(account_kind)
            .iter()
            .flat_map(|entry| entry.requirement.scopes.iter().cloned())
            .collect()
    }

    pub fn is_current(&self, generation: u64, packs: &BTreeMap<String, bool>) -> bool {
        self.generation == generation && &self.packs == packs
    }
}

/// Host-side accessor that assembles [`ExternalAccountRuntimeSnapshot`].
#[async_trait]
pub trait ExternalAccountRuntimeSource: Send + Sync {
    /// Generation of the current runtime; bumped on every rebuild.
    fn generation(&self) -> u64;
    /// Effective pack switches.
    fn packs(&self) -> BTreeMap<String, bool>;
    async fn snapshot(&self)
    -> Result<ExternalAccountRuntimeSnapshot, ExternalAccountServiceError>;
}

/// Cached accessor over an [`ExternalAccountRuntimeSource`].
#[derive(Clone)]
pub struct ExternalAccountRegistry {
    source: Arc<dyn ExternalAccountRuntimeSource>,
    cached: Arc<tokio::sync::Mutex<Option<Arc<ExternalAccountRuntimeSnapshot>>>>,
}

impl ExternalAccountRegistry {
    pub fn new(source: Arc<dyn ExternalAccountRuntimeSource>) -> Self {
        Self {
            source,
            cached: Arc::new(tokio::sync::Mutex::new(None)),
        }
    }

    /// Current snapshot, refreshed lazily when the runtime generation or the
    /// pack switches moved on.
    pub async fn current(
        &self,
    ) -> Result<Arc<ExternalAccountRuntimeSnapshot>, ExternalAccountServiceError> {
        let generation = self.source.generation();
        let packs = self.source.packs();
        {
            let cached = self.cached.lock().await;
            if let Some(snapshot) = cached.as_ref()
                && snapshot.is_current(generation, &packs)
            {
                return Ok(snapshot.clone());
            }
        }
        let snapshot = Arc::new(self.source.snapshot().await?);
        *self.cached.lock().await = Some(snapshot.clone());
        Ok(snapshot)
    }

    /// Drop the cached runtime snapshot. Called when dynamic providers (MCP
    /// OAuth discovery) are added or refreshed outside a runtime rebuild.
    pub async fn invalidate(&self) {
        *self.cached.lock().await = None;
    }

    /// Provider declaration plus the engine able to drive it.
    pub async fn provider(
        &self,
        provider_id: &str,
    ) -> Result<(RegisteredProvider, Option<Arc<dyn OAuth2Engine>>), ExternalAccountServiceError>
    {
        let snapshot = self.current().await?;
        let provider = snapshot
            .provider(provider_id)
            .ok_or(ExternalAccountServiceError::ProviderNotFound)?
            .clone();
        let engine = snapshot.engine_for(&provider.pack_id);
        Ok((provider, engine))
    }

    /// Provider declaration with a ready engine; `EngineNotInstalled` when
    /// no engine can serve it.
    pub async fn provider_with_engine(
        &self,
        provider_id: &str,
    ) -> Result<(RegisteredProvider, Arc<dyn OAuth2Engine>), ExternalAccountServiceError> {
        let (provider, engine) = self.provider(provider_id).await?;
        let engine = engine.ok_or(ExternalAccountServiceError::EngineNotInstalled)?;
        Ok((provider, engine))
    }
}
