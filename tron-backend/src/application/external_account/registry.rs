//! Lazy view of the OAuth2 providers, account requirements and engines that
//! the enabled capability packs currently contribute.
//!
//! Reading manifests and the Framework registry is relatively expensive, so
//! the last snapshot is cached until the host's runtime generation or pack
//! switches change. No hook is needed in the capability queue: every pack
//! change rebuilds the runtime and bumps the generation.

use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    sync::{Arc, RwLock},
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

/// Inert provider metadata for catalog and account views.
///
/// Unlike [`RegisteredProvider`], MCP OAuth entries never decrypt their client
/// secret just to render the settings page.
#[derive(Debug, Clone)]
pub struct ExternalAccountCatalogProvider {
    pub pack_id: String,
    pub pack_name: String,
    pub spec: OAuth2ProviderSpec,
    pub resource: Option<String>,
    /// True when managed credentials include a non-empty client secret, even
    /// when the ciphertext was not decrypted in memory.
    pub has_managed_client_secret: bool,
}

impl From<&RegisteredProvider> for ExternalAccountCatalogProvider {
    fn from(provider: &RegisteredProvider) -> Self {
        let has_managed_client_secret = provider
            .spec
            .client_secret
            .as_ref()
            .is_some_and(|secret| !secret.is_empty());
        Self {
            pack_id: provider.pack_id.clone(),
            pack_name: provider.pack_name.clone(),
            spec: provider.spec.clone(),
            resource: provider.resource.clone(),
            has_managed_client_secret,
        }
    }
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

/// Computes `(engine_pack_ids, has_fallback_engine)` matching
/// [`ExternalAccountRuntimeSnapshot::engine_for`].
pub fn compute_engine_availability<'a>(
    engines: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    selected_engine: Option<&str>,
) -> (BTreeSet<String>, bool) {
    let mut count = 0usize;
    let mut has_selected = false;
    let mut has_default = false;
    let mut pack_ids = BTreeSet::new();
    for (implementation_id, pack_id) in engines {
        count += 1;
        if selected_engine == Some(implementation_id) {
            has_selected = true;
        }
        if implementation_id == ExternalAccountRuntimeSnapshot::DEFAULT_ENGINE_ID {
            has_default = true;
        }
        if let Some(pack_id) = pack_id {
            pack_ids.insert(pack_id.to_owned());
        }
    }
    (pack_ids, has_selected || has_default || count == 1)
}

/// Inert catalog snapshot of providers, account requirements and engine
/// readiness. Reading it never initializes the `Framework` or blocks on agent
/// execution admission (`config_lock`).
#[derive(Debug, Default)]
pub struct ExternalAccountCatalogSnapshot {
    pub generation: u64,
    pub packs: BTreeMap<String, bool>,
    pub runtime_initialized: bool,
    pub providers: Vec<ExternalAccountCatalogProvider>,
    pub requirements: Vec<PackAccountRequirement>,
    pub engine_pack_ids: BTreeSet<String>,
    pub has_fallback_engine: bool,
}

impl ExternalAccountCatalogSnapshot {
    pub fn provider(&self, provider_id: &str) -> Option<&ExternalAccountCatalogProvider> {
        self.providers.iter().find(|p| p.spec.id == provider_id)
    }

    pub fn is_engine_ready(&self, pack_id: &str) -> bool {
        self.has_fallback_engine || self.engine_pack_ids.contains(pack_id)
    }

    /// Requirements of every enabled pack for one account kind.
    pub fn requirements_for<'a>(&'a self, account_kind: &str) -> Vec<&'a PackAccountRequirement> {
        self.requirements
            .iter()
            .filter(|entry| entry.requirement.account_kind == account_kind)
            .collect()
    }

    pub fn is_current(
        &self,
        generation: u64,
        packs: &BTreeMap<String, bool>,
        runtime_initialized: bool,
    ) -> bool {
        self.generation == generation
            && self.runtime_initialized == runtime_initialized
            && &self.packs == packs
    }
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

    pub fn to_catalog_snapshot(
        &self,
        runtime_initialized: bool,
    ) -> ExternalAccountCatalogSnapshot {
        let (engine_pack_ids, has_fallback_engine) = compute_engine_availability(
            self.engines
                .iter()
                .map(|engine| (engine.implementation_id.as_str(), engine.pack_id.as_deref())),
            self.selected_engine.as_deref(),
        );
        ExternalAccountCatalogSnapshot {
            generation: self.generation,
            packs: self.packs.clone(),
            runtime_initialized,
            providers: self
                .providers
                .iter()
                .map(ExternalAccountCatalogProvider::from)
                .collect(),
            requirements: self.requirements.clone(),
            engine_pack_ids,
            has_fallback_engine,
        }
    }
}

/// Host-side accessor that assembles [`ExternalAccountCatalogSnapshot`] and
/// [`ExternalAccountRuntimeSnapshot`].
#[async_trait]
pub trait ExternalAccountRuntimeSource: Send + Sync {
    /// Generation of the current runtime; bumped on every rebuild.
    fn generation(&self) -> u64;
    /// Effective pack switches.
    fn packs(&self) -> BTreeMap<String, bool>;
    /// Whether the live `Framework` runtime is currently initialized.
    fn runtime_initialized(&self) -> bool {
        false
    }
    /// Inert catalog view without booting the `Framework` or blocking on
    /// `config_lock`.
    async fn catalog(&self) -> Result<ExternalAccountCatalogSnapshot, ExternalAccountServiceError> {
        let snapshot = self.snapshot().await?;
        Ok(snapshot.to_catalog_snapshot(self.runtime_initialized()))
    }
    async fn snapshot(
        &self,
    ) -> Result<ExternalAccountRuntimeSnapshot, ExternalAccountServiceError>;
}

struct CachedEntry<T> {
    epoch: u64,
    value: Option<Arc<T>>,
}

/// Single-flight cache whose `invalidate` never blocks on an in-flight load
/// and prevents stale loads from overwriting the cleared slot.
struct SnapshotCache<T> {
    entry: RwLock<CachedEntry<T>>,
    refresh: tokio::sync::Mutex<()>,
}

impl<T> SnapshotCache<T> {
    fn new() -> Self {
        Self {
            entry: RwLock::new(CachedEntry {
                epoch: 0,
                value: None,
            }),
            refresh: tokio::sync::Mutex::new(()),
        }
    }

    fn get_if_current(&self, is_current: impl Fn(&T) -> bool) -> Option<Arc<T>> {
        self.entry
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .value
            .as_ref()
            .filter(|value| is_current(value))
            .cloned()
    }

    async fn get_or_load<F, Fut>(
        &self,
        is_current: impl Fn(&T) -> bool,
        load: F,
    ) -> Result<Arc<T>, ExternalAccountServiceError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, ExternalAccountServiceError>>,
    {
        if let Some(value) = self.get_if_current(&is_current) {
            return Ok(value);
        }
        let _guard = self.refresh.lock().await;
        if let Some(value) = self.get_if_current(&is_current) {
            return Ok(value);
        }
        let start_epoch = self
            .entry
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .epoch;
        let value = Arc::new(load().await?);
        let mut entry = self.entry.write().unwrap_or_else(|error| error.into_inner());
        if entry.epoch == start_epoch {
            entry.value = Some(value.clone());
        }
        Ok(value)
    }

    fn invalidate(&self) {
        let mut entry = self.entry.write().unwrap_or_else(|error| error.into_inner());
        entry.epoch = entry.epoch.wrapping_add(1);
        entry.value = None;
    }
}

/// Cached accessor over an [`ExternalAccountRuntimeSource`].
#[derive(Clone)]
pub struct ExternalAccountRegistry {
    source: Arc<dyn ExternalAccountRuntimeSource>,
    cached_catalog: Arc<SnapshotCache<ExternalAccountCatalogSnapshot>>,
    cached_runtime: Arc<SnapshotCache<ExternalAccountRuntimeSnapshot>>,
}

impl ExternalAccountRegistry {
    pub fn new(source: Arc<dyn ExternalAccountRuntimeSource>) -> Self {
        Self {
            source,
            cached_catalog: Arc::new(SnapshotCache::new()),
            cached_runtime: Arc::new(SnapshotCache::new()),
        }
    }

    /// Current inert catalog snapshot, refreshed lazily with single-flight
    /// coalescing. Never initializes the `Framework` or waits for `config_lock`.
    pub async fn catalog(
        &self,
    ) -> Result<Arc<ExternalAccountCatalogSnapshot>, ExternalAccountServiceError> {
        let generation = self.source.generation();
        let packs = self.source.packs();
        let runtime_initialized = self.source.runtime_initialized();
        self.cached_catalog
            .get_or_load(
                |snapshot| snapshot.is_current(generation, &packs, runtime_initialized),
                || self.source.catalog(),
            )
            .await
    }

    /// Current live runtime snapshot, refreshed lazily with single-flight
    /// coalescing when the runtime generation or the pack switches moved on.
    pub async fn current(
        &self,
    ) -> Result<Arc<ExternalAccountRuntimeSnapshot>, ExternalAccountServiceError> {
        let generation = self.source.generation();
        let packs = self.source.packs();
        self.cached_runtime
            .get_or_load(
                |snapshot| snapshot.is_current(generation, &packs),
                || self.source.snapshot(),
            )
            .await
    }

    /// Drop cached catalog and runtime snapshots. Called when dynamic providers
    /// (MCP OAuth discovery) are added or refreshed outside a runtime rebuild.
    pub async fn invalidate(&self) {
        self.cached_catalog.invalidate();
        self.cached_runtime.invalidate();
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
