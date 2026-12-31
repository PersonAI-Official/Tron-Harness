use std::{
    collections::{BTreeMap, HashMap},
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use eliteforge_agent_capability_runtime::{
    BackendEntrypoint, CapabilityPackManifest, PackRuntimeKind,
};
use futures_util::StreamExt;
use regex::Regex;
use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH, USER_AGENT};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Mutex, Semaphore};

use crate::application::{
    capability::error::CapabilityCenterError, system_config::BackendRuntimeConfig,
};

pub const MAX_PACK_ZIP_BYTES: usize = 128 * 1024 * 1024;
const MAX_INDEX_JSON_BYTES: usize = 16 * 1024 * 1024;
const MAX_GITHUB_API_BYTES: usize = 4 * 1024 * 1024;
const MAX_README_BYTES: usize = 512 * 1024;
const MAX_MANIFEST_IN_ZIP_BYTES: u64 = 1024 * 1024;
const MAX_SIGNATURE_IN_ZIP_BYTES: u64 = 64 * 1024;
const MAX_ZIP_ENTRIES: usize = 10_000;
const MAX_README_CACHE_ENTRIES: usize = 128;
const MAX_GITHUB_RELEASE_CACHE_ENTRIES: usize = 32;
const MAX_CONCURRENT_DOWNLOADS: usize = 2;
const README_CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const GITHUB_RELEASE_CACHE_TTL: Duration = Duration::from_secs(10 * 60);
const GITHUB_USER_AGENT: &str = concat!("Tron-Capability-Center/", env!("CARGO_PKG_VERSION"));
const OFFICIAL_GITHUB_OWNERS: [&str; 1] = ["PersonAI-Official"];
const ALLOWED_GITHUB_HOSTS: [&str; 6] = [
    "github.com",
    "api.github.com",
    "raw.githubusercontent.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "codeload.github.com",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformScope {
    Universal,
    PlatformSpecific,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformTarget {
    pub os: String,
    pub arch: String,
    pub platform_key: String,
}

#[derive(Clone, Debug)]
pub struct HostPlatform {
    pub os: &'static str,
    pub arch: &'static str,
    pub platform_key: String,
}

pub fn current_host_platform() -> HostPlatform {
    let wsl = is_wsl();
    let os = if wsl {
        "wsl"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    HostPlatform {
        os,
        arch: std::env::consts::ARCH,
        platform_key: eliteforge_agent_capability_runtime::platform_key(),
    }
}

fn is_wsl() -> bool {
    static WSL: OnceLock<bool> = OnceLock::new();
    *WSL.get_or_init(|| {
        cfg!(target_os = "linux")
            && std::fs::read_to_string("/proc/sys/kernel/osrelease")
                .is_ok_and(|value| value.to_ascii_lowercase().contains("microsoft"))
    })
}

pub fn is_compatible_with_host(
    scope: PlatformScope,
    platforms: &[PlatformTarget],
    manifest: Option<&CapabilityPackManifest>,
) -> bool {
    let host = current_host_platform();
    if let Some(manifest) = manifest {
        // Three-tier manifests carry explicit platform/runtime metadata. The
        // legacy projection (`platformScope`/`platforms`) is derived from the
        // same values, so prefer the manifest when it is present.
        match manifest.runtime {
            Some(PackRuntimeKind::Declarative) => {
                return manifest.platform.as_deref() == Some("any");
            }
            Some(PackRuntimeKind::Wasm) => {
                // The host can list WASM packages on every platform; execution
                // still requires the host's WASM runtime to be enabled.
                return manifest.platform.as_deref() == Some("any")
                    && wasm_runtime_compatible();
            }
            Some(PackRuntimeKind::Native) => {
                let platform_match = manifest.platform.as_deref().is_some_and(|platform| {
                    platform == format!("{}-{}", host.os, host.arch)
                        || platforms.iter().any(|target| {
                            target.os == host.os
                                && target.arch == host.arch
                                && target.platform_key == host.platform_key
                        })
                });
                let backend_match = manifest
                    .backend
                    .as_ref()
                    .and_then(|backend| {
                        backend
                            .native_executable(&host.platform_key)
                            .or_else(|| backend.native_executable("native"))
                    })
                    .is_some();
                return platform_match && backend_match;
            }
            None => {}
        }
    }
    match scope {
        PlatformScope::Universal => manifest.is_none_or(|m| {
            !matches!(m.backend, Some(BackendEntrypoint::Native { .. }))
        }),
        PlatformScope::PlatformSpecific => {
            let platform_match = platforms.iter().any(|target| {
                target.os == host.os
                    && target.arch == host.arch
                    && target.platform_key == host.platform_key
            });
            let backend_match = manifest.is_none_or(|m| {
                m.backend
                    .as_ref()
                    .and_then(|b| {
                        b.native_executable(&host.platform_key)
                            .or_else(|| b.native_executable("native"))
                    })
                    .is_some()
            });
            platform_match && backend_match
        }
    }
}

/// Whether this host can execute Tier 2b WASM packs. Tron does not enable the
/// optional WASM runtime yet; packages still list as compatible and installable
/// on every platform until the runtime feature is wired in.
fn wasm_runtime_compatible() -> bool {
    eliteforge_agent_capability_runtime::wasm_runtime_available()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryRelease {
    pub release_id: String,
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub asset_url: String,
    pub sha256: String,
    pub file_size: u64,
    pub downloads: Option<u64>,
    pub release_notes: Option<String>,
    pub signing_key_id: Option<String>,
    pub platform_scope: PlatformScope,
    pub platforms: Vec<PlatformTarget>,
    pub manifest_value: serde_json::Value,
    #[serde(skip)]
    pub parsed_manifest: Option<CapabilityPackManifest>,
}

pub type LocalizedTextMap = BTreeMap<String, String>;

/// Resolve a localized text map for the requested locale (e.g. `zh-CN`, `en-US`, `en`).
pub fn resolve_localized_text(map: &LocalizedTextMap, locale: &str) -> String {
    if let Some(exact) = map.get(locale) {
        return exact.clone();
    }
    let normalized = locale.replace('_', "-");
    if let Some(exact) = map.get(&normalized) {
        return exact.clone();
    }
    if let Some((lang, _)) = normalized.split_once('-') {
        if let Some(val) = map.get(lang) {
            return val.clone();
        }
        let prefix = format!("{lang}-");
        if let Some((_, val)) = map.iter().find(|(k, _)| k.starts_with(&prefix)) {
            return val.clone();
        }
    }
    map.get("zh-CN")
        .or_else(|| map.get("en"))
        .or_else(|| map.values().next())
        .cloned()
        .unwrap_or_default()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryPack {
    pub pack_id: String,
    pub name: String,
    pub description: LocalizedTextMap,
    pub repo: String,
    pub repo_url: String,
    pub source: String,
    pub category: Option<String>,
    #[serde(default)]
    pub categories: Vec<String>,
    pub author: String,
    pub stars: Option<u64>,
    pub readme_url: Option<String>,
    /// First-class three-tier metadata from the market index.
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub runtime: Option<String>,
    pub platform_scope: PlatformScope,
    pub platforms: Vec<PlatformTarget>,
    pub releases: Vec<RegistryRelease>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryIndex {
    pub schema_version: u32,
    pub generated_at: Option<String>,
    pub categories: Vec<String>,
    pub packs: Vec<RegistryPack>,
}

#[derive(Clone, Debug)]
pub struct IndexFetchOutcome {
    pub index: Arc<RegistryIndex>,
    pub stale: bool,
}

#[derive(Clone, Debug)]
pub struct ResolvedReleaseDetail {
    pub pack_id: String,
    pub release_id: String,
    pub name: String,
    pub description: LocalizedTextMap,
    pub author: String,
    pub version: String,
    pub source: String,
    pub category: Option<String>,
    pub categories: Vec<String>,
    pub stars: Option<u64>,
    pub repo_url: String,
    pub file_size: u64,
    pub downloads: Option<u64>,
    pub platform_scope: PlatformScope,
    pub platforms: Vec<PlatformTarget>,
    pub compatible_with_current_platform: bool,
    pub manifest_value: serde_json::Value,
    pub manifest: CapabilityPackManifest,
    pub readme: Option<String>,
    pub readme_url: Option<String>,
    pub release_notes: Option<String>,
    pub signing_key_id: Option<String>,
    pub asset_url: String,
    pub expected_sha256: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubReleaseAssetView {
    pub release_id: String,
    pub asset_name: String,
    pub file_size: Option<u64>,
    pub recommended: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubReleaseTagView {
    pub tag: String,
    pub version: String,
    pub prerelease: bool,
    pub published_at: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubRepoInspection {
    pub repo: String,
    pub repo_url: String,
    pub description: Option<String>,
    pub stars: Option<u64>,
    pub selected_tag: String,
    pub tags: Vec<GithubReleaseTagView>,
    pub assets: Vec<GithubReleaseAssetView>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiskIndexCache {
    registry_url: String,
    etag: Option<String>,
    fetched_at_ms: i64,
    raw_index_json: String,
}

struct LoadedDiskIndexCache {
    registry_url: String,
    etag: Option<String>,
    fetched_at_ms: i64,
    raw_index_json: String,
    index: RegistryIndex,
}

struct MemoryIndexCache {
    registry_url: String,
    etag: Option<String>,
    fetched_at: Instant,
    raw_index_json: String,
    index: Arc<RegistryIndex>,
}

struct CachedReadme {
    fetched_at: Instant,
    content: Option<String>,
}

struct CachedGithubRelease {
    fetched_at: Instant,
    detail: ResolvedReleaseDetail,
}

struct RefreshInFlightGuard<'a>(&'a AtomicBool);

impl Drop for RefreshInFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Clone)]
pub struct GitHubCapabilityRegistry {
    inner: Arc<RegistryInner>,
}

struct RegistryInner {
    runtime_config: BackendRuntimeConfig,
    cache_dir: PathBuf,
    http_client: reqwest::Client,
    index_lock: Mutex<()>,
    index_cache: Mutex<Option<MemoryIndexCache>>,
    index_refresh_in_flight: AtomicBool,
    index_refresh_failed: AtomicBool,
    readme_cache: Mutex<HashMap<String, CachedReadme>>,
    github_release_cache: Mutex<HashMap<(String, String), CachedGithubRelease>>,
    download_semaphore: Semaphore,
}

impl GitHubCapabilityRegistry {
    pub fn new(runtime_config: BackendRuntimeConfig, cache_dir: PathBuf) -> Self {
        let policy_config = runtime_config.clone();
        let redirect_policy = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            let cfg = policy_config.snapshot().capability_center;
            if is_url_allowed_with_config(attempt.url(), &cfg) {
                attempt.follow()
            } else {
                attempt.error("redirect target host is not allowed")
            }
        });
        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(10))
            .redirect(redirect_policy)
            .build()
            .expect("capability registry HTTP client should initialize");

        Self {
            inner: Arc::new(RegistryInner {
                runtime_config,
                cache_dir,
                http_client,
                index_lock: Mutex::new(()),
                index_cache: Mutex::new(None),
                index_refresh_in_flight: AtomicBool::new(false),
                index_refresh_failed: AtomicBool::new(false),
                readme_cache: Mutex::new(HashMap::new()),
                github_release_cache: Mutex::new(HashMap::new()),
                download_semaphore: Semaphore::new(MAX_CONCURRENT_DOWNLOADS),
            }),
        }
    }

    pub fn config_snapshot(&self) -> crate::config::CapabilityCenterConfig {
        self.inner.runtime_config.snapshot().capability_center
    }

    pub async fn invalidate_cache(&self) {
        *self.inner.index_cache.lock().await = None;
        self.inner
            .index_refresh_failed
            .store(false, Ordering::Release);
        self.inner.readme_cache.lock().await.clear();
        self.inner.github_release_cache.lock().await.clear();
        let path = self.index_cache_path();
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_file(path)).await;
    }

    fn index_cache_path(&self) -> PathBuf {
        self.inner.cache_dir.join("index-cache.json")
    }

    fn zip_cache_path(&self, sha256: &str) -> PathBuf {
        self.inner
            .cache_dir
            .join("zip-cache")
            .join(format!("{sha256}.zip"))
    }

    pub async fn get_index(
        &self,
        force_refresh: bool,
    ) -> Result<IndexFetchOutcome, CapabilityCenterError> {
        if force_refresh {
            return self.refresh_index(true).await;
        }
        let cfg = self.inner.runtime_config.snapshot().capability_center;
        let ttl = Duration::from_secs(cfg.index_ttl_seconds);

        if let Some(cached) = self.inner.index_cache.lock().await.as_ref()
            && cached.registry_url == cfg.registry_url
            && cached.fetched_at.elapsed() < ttl
        {
            return Ok(IndexFetchOutcome {
                index: cached.index.clone(),
                stale: false,
            });
        }

        let disk_cache = self.read_disk_index_cache(&cfg.registry_url).await;
        if let Some(disk) = &disk_cache
            && disk_cache_fresh(disk.fetched_at_ms, cfg.index_ttl_seconds)
        {
            let memory = memory_cache_from_disk(disk);
            let index = memory.index.clone();
            *self.inner.index_cache.lock().await = Some(memory);
            return Ok(IndexFetchOutcome {
                index,
                stale: false,
            });
        }

        // A cold registry must not block the page on a network round-trip.
        // Serve whatever is on disk immediately and revalidate in the background.
        let memory = self
            .inner
            .index_cache
            .lock()
            .await
            .as_ref()
            .filter(|c| c.registry_url == cfg.registry_url)
            .map(|c| c.index.clone());
        let stale_index = match (memory, disk_cache) {
            (Some(index), _) => Some(index),
            (None, Some(disk)) => {
                let memory = memory_cache_from_disk(&disk);
                let index = memory.index.clone();
                *self.inner.index_cache.lock().await = Some(memory);
                Some(index)
            }
            (None, None) => None,
        };
        if let Some(index) = stale_index {
            let stale = self.inner.index_refresh_failed.load(Ordering::Acquire);
            self.spawn_background_refresh();
            return Ok(IndexFetchOutcome { index, stale });
        }

        self.refresh_index(false).await
    }

    /// Fetch the registry index under the single-flight lock. Callers that
    /// waited for a concurrent refresh re-check the cache before hitting the
    /// network again.
    async fn refresh_index(
        &self,
        force_refresh: bool,
    ) -> Result<IndexFetchOutcome, CapabilityCenterError> {
        let _guard = self.inner.index_lock.lock().await;
        let cfg = self.inner.runtime_config.snapshot().capability_center;
        let ttl = Duration::from_secs(cfg.index_ttl_seconds);

        if !force_refresh
            && let Some(cached) = self.inner.index_cache.lock().await.as_ref()
            && cached.registry_url == cfg.registry_url
            && cached.fetched_at.elapsed() < ttl
        {
            return Ok(IndexFetchOutcome {
                index: cached.index.clone(),
                stale: false,
            });
        }

        let disk_cache = self.read_disk_index_cache(&cfg.registry_url).await;
        if !force_refresh
            && let Some(disk) = &disk_cache
            && disk_cache_fresh(disk.fetched_at_ms, cfg.index_ttl_seconds)
        {
            let memory = memory_cache_from_disk(disk);
            let index = memory.index.clone();
            *self.inner.index_cache.lock().await = Some(memory);
            return Ok(IndexFetchOutcome {
                index,
                stale: false,
            });
        }

        let etag = self
            .inner
            .index_cache
            .lock()
            .await
            .as_ref()
            .filter(|c| c.registry_url == cfg.registry_url)
            .and_then(|c| c.etag.clone())
            .or_else(|| disk_cache.as_ref().and_then(|d| d.etag.clone()));

        match self.fetch_remote_index(&cfg, etag.as_deref()).await {
            Ok(Some((index, raw_index_json, new_etag))) => {
                self.inner
                    .index_refresh_failed
                    .store(false, Ordering::Release);
                let now_ms = chrono::Utc::now().timestamp_millis();
                let index = Arc::new(index);
                self.write_disk_index_cache(&DiskIndexCache {
                    registry_url: cfg.registry_url.clone(),
                    etag: new_etag.clone(),
                    fetched_at_ms: now_ms,
                    raw_index_json: raw_index_json.clone(),
                })
                .await;
                *self.inner.index_cache.lock().await = Some(MemoryIndexCache {
                    registry_url: cfg.registry_url.clone(),
                    etag: new_etag,
                    fetched_at: Instant::now(),
                    raw_index_json,
                    index: index.clone(),
                });
                Ok(IndexFetchOutcome {
                    index,
                    stale: false,
                })
            }
            Ok(None) => {
                // HTTP 304 Not Modified: refresh TTL on cached index.
                self.inner
                    .index_refresh_failed
                    .store(false, Ordering::Release);
                if let Some(existing) = self
                    .inner
                    .index_cache
                    .lock()
                    .await
                    .as_mut()
                    .filter(|c| c.registry_url == cfg.registry_url)
                {
                    existing.fetched_at = Instant::now();
                    let index = existing.index.clone();
                    let refreshed_disk = DiskIndexCache {
                        registry_url: cfg.registry_url.clone(),
                        etag: existing.etag.clone(),
                        fetched_at_ms: chrono::Utc::now().timestamp_millis(),
                        raw_index_json: existing.raw_index_json.clone(),
                    };
                    self.write_disk_index_cache(&refreshed_disk).await;
                    return Ok(IndexFetchOutcome {
                        index,
                        stale: false,
                    });
                }
                if let Some(disk) = disk_cache {
                    let now_ms = chrono::Utc::now().timestamp_millis();
                    let refreshed_disk = DiskIndexCache {
                        registry_url: disk.registry_url,
                        etag: disk.etag.clone(),
                        fetched_at_ms: now_ms,
                        raw_index_json: disk.raw_index_json.clone(),
                    };
                    self.write_disk_index_cache(&refreshed_disk).await;
                    let index = Arc::new(disk.index);
                    *self.inner.index_cache.lock().await = Some(MemoryIndexCache {
                        registry_url: cfg.registry_url.clone(),
                        etag: disk.etag,
                        fetched_at: Instant::now(),
                        raw_index_json: disk.raw_index_json,
                        index: index.clone(),
                    });
                    return Ok(IndexFetchOutcome {
                        index,
                        stale: false,
                    });
                }
                Err(CapabilityCenterError::RemoteFailed(
                    "Registry returned 304 without a local cache".into(),
                ))
            }
            Err(error) => {
                self.inner
                    .index_refresh_failed
                    .store(true, Ordering::Release);
                if let Some(cached) = self
                    .inner
                    .index_cache
                    .lock()
                    .await
                    .as_ref()
                    .filter(|c| c.registry_url == cfg.registry_url)
                {
                    tracing::warn!(%error, "capability registry refresh failed; serving stale memory cache");
                    return Ok(IndexFetchOutcome {
                        index: cached.index.clone(),
                        stale: true,
                    });
                }
                if let Some(disk) = disk_cache {
                    tracing::warn!(%error, "capability registry refresh failed; serving stale disk cache");
                    return Ok(IndexFetchOutcome {
                        index: Arc::new(disk.index),
                        stale: true,
                    });
                }
                Err(error)
            }
        }
    }

    fn spawn_background_refresh(&self) {
        if self
            .inner
            .index_refresh_in_flight
            .swap(true, Ordering::AcqRel)
        {
            return;
        }
        let registry = self.clone();
        match tokio::runtime::Handle::try_current() {
            Ok(handle) => {
                handle.spawn(async move {
                    let _in_flight = RefreshInFlightGuard(&registry.inner.index_refresh_in_flight);
                    if let Err(error) = registry.refresh_index(false).await {
                        tracing::warn!(%error, "capability registry background refresh failed");
                    }
                });
            }
            Err(_) => {
                self.inner
                    .index_refresh_in_flight
                    .store(false, Ordering::Release);
            }
        }
    }

    async fn fetch_remote_index(
        &self,
        cfg: &crate::config::CapabilityCenterConfig,
        etag: Option<&str>,
    ) -> Result<Option<(RegistryIndex, String, Option<String>)>, CapabilityCenterError> {
        let mut last_error: Option<CapabilityCenterError> = None;
        for candidate in candidate_urls(&cfg.registry_url, &cfg.mirror_base_url) {
            let mut request = self
                .inner
                .http_client
                .get(&candidate)
                .header(USER_AGENT, GITHUB_USER_AGENT)
                .header(ACCEPT, "application/json");
            if let Some(etag) = etag {
                request = request.header(IF_NONE_MATCH, etag);
            }
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) => {
                    tracing::warn!(url = %candidate, %error, "registry index request failed");
                    last_error = Some(CapabilityCenterError::RemoteFailed(error.to_string()));
                    continue;
                }
            };
            if response.status() == reqwest::StatusCode::NOT_MODIFIED {
                return Ok(None);
            }
            if !response.status().is_success() {
                let status = response.status();
                tracing::warn!(url = %candidate, %status, "registry index returned non-success status");
                last_error = Some(CapabilityCenterError::RemoteFailed(format!("HTTP {status}")));
                continue;
            }
            if is_html_response(&response) {
                tracing::warn!(url = %candidate, "registry index returned HTML instead of JSON");
                last_error = Some(CapabilityCenterError::RemoteFailed(
                    "Unexpected HTML response from registry".into(),
                ));
                continue;
            }
            let next_etag = response
                .headers()
                .get(ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let bytes = match read_limited_bytes(response, MAX_INDEX_JSON_BYTES).await {
                Ok(bytes) => bytes,
                Err(error) => {
                    last_error = Some(error);
                    continue;
                }
            };
            match parse_and_validate_index(&bytes) {
                Ok(index) => {
                    let raw_index_json = String::from_utf8(bytes).map_err(|error| {
                        CapabilityCenterError::RemoteFailed(format!(
                            "registry index is not valid UTF-8: {error}"
                        ))
                    })?;
                    return Ok(Some((index, raw_index_json, next_etag)));
                }
                Err(error) => {
                    tracing::warn!(url = %candidate, %error, "invalid registry index payload");
                    last_error = Some(error);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| {
            CapabilityCenterError::RemoteFailed("Failed to fetch capability registry index".into())
        }))
    }

    pub async fn fetch_readme(&self, url: &str) -> Option<String> {
        let Ok(parsed) = reqwest::Url::parse(url) else {
            return None;
        };
        if parsed.scheme() != "https"
            || parsed.host_str() != Some("raw.githubusercontent.com")
            || parsed.port_or_known_default() != Some(443)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return None;
        }
        if let Some(cached) = self.inner.readme_cache.lock().await.get(url)
            && cached.fetched_at.elapsed() < README_CACHE_TTL
        {
            return cached.content.clone();
        }
        let cfg = self.inner.runtime_config.snapshot().capability_center;
        let mut content = None;
        for candidate in candidate_urls(url, &cfg.mirror_base_url) {
            let Ok(response) = self
                .inner
                .http_client
                .get(&candidate)
                .header(USER_AGENT, GITHUB_USER_AGENT)
                .header(ACCEPT, "text/plain, text/markdown")
                .send()
                .await
            else {
                continue;
            };
            if !response.status().is_success() || is_html_response(&response) {
                continue;
            }
            if let Ok(bytes) = read_limited_bytes(response, MAX_README_BYTES).await
                && let Ok(text) = String::from_utf8(bytes)
            {
                content = Some(text);
                break;
            }
        }
        let mut cache = self.inner.readme_cache.lock().await;
        cache.retain(|_, entry| entry.fetched_at.elapsed() < README_CACHE_TTL);
        if cache.len() >= MAX_README_CACHE_ENTRIES
            && let Some(oldest_key) = cache
                .iter()
                .min_by_key(|(_, entry)| entry.fetched_at)
                .map(|(k, _)| k.clone())
        {
            cache.remove(&oldest_key);
        }
        cache.insert(
            url.to_owned(),
            CachedReadme {
                fetched_at: Instant::now(),
                content: content.clone(),
            },
        );
        content
    }

    pub async fn resolve_release(
        &self,
        release_id: &str,
        locale: &str,
    ) -> Result<ResolvedReleaseDetail, CapabilityCenterError> {
        self.resolve_release_with_expected_sha256(release_id, locale, None)
            .await
    }

    pub async fn resolve_release_with_expected_sha256(
        &self,
        release_id: &str,
        locale: &str,
        expected_sha256: Option<&str>,
    ) -> Result<ResolvedReleaseDetail, CapabilityCenterError> {
        self.resolve_release_inner(release_id, locale, expected_sha256, true)
            .await
    }

    pub async fn resolve_release_for_install(
        &self,
        release_id: &str,
        locale: &str,
        expected_sha256: &str,
    ) -> Result<ResolvedReleaseDetail, CapabilityCenterError> {
        self.resolve_release_inner(release_id, locale, Some(expected_sha256), false)
            .await
    }

    async fn resolve_release_inner(
        &self,
        release_id: &str,
        locale: &str,
        expected_sha256: Option<&str>,
        include_readme: bool,
    ) -> Result<ResolvedReleaseDetail, CapabilityCenterError> {
        if let Some(encoded) = release_id.strip_prefix("gh:") {
            return self
                .resolve_github_release(encoded, locale, expected_sha256, include_readme)
                .await;
        }
        let Some((pack_id, version)) = parse_registry_release_id(release_id) else {
            return Err(CapabilityCenterError::ReleaseUnavailable);
        };
        let mut outcome = self.get_index(false).await?;
        let mut found = find_registry_release(&outcome.index, pack_id, version);
        if found.is_none()
            && let Ok(refreshed) = self.get_index(true).await {
                outcome = refreshed;
                found = find_registry_release(&outcome.index, pack_id, version);
            }
        let (pack, release) = found.ok_or(CapabilityCenterError::ReleaseUnavailable)?;
        if let Some(pinned) = expected_sha256
            && !release.sha256.eq_ignore_ascii_case(pinned)
        {
            return Err(CapabilityCenterError::IntegrityMismatch(
                "Release archive digest changed since review".into(),
            ));
        }
        let manifest = match &release.parsed_manifest {
            Some(m) => m.clone(),
            None => serde_json::from_value::<CapabilityPackManifest>(release.manifest_value.clone())
                .map_err(|_| CapabilityCenterError::ReleaseUnavailable)?,
        };
        let (readme, readme_url) = if include_readme {
            match &pack.readme_url {
                Some(url) => {
                    let prefer_zh = locale.to_ascii_lowercase().starts_with("zh");
                    let mut fetched = None;
                    if prefer_zh
                        && let Some(zh_url) = sibling_readme_url(url, "README.zh-CN.md")
                        && zh_url != *url
                        && let Some(text) = self.fetch_readme(&zh_url).await
                    {
                        fetched = Some((text, zh_url));
                    }
                    match fetched {
                        Some((text, zh_url)) => (Some(text), Some(zh_url)),
                        None => (
                            self.fetch_readme(url).await,
                            Some(url.clone()),
                        ),
                    }
                }
                None => (None, None),
            }
        } else {
            (None, pack.readme_url.clone())
        };
        let compatible =
            is_compatible_with_host(release.platform_scope, &release.platforms, Some(&manifest));
        Ok(ResolvedReleaseDetail {
            pack_id: pack.pack_id.clone(),
            release_id: release.release_id.clone(),
            name: pack.name.clone(),
            description: pack.description.clone(),
            author: pack.author.clone(),
            version: release.version.clone(),
            source: pack.source.clone(),
            category: pack.category.clone(),
            categories: pack.categories.clone(),
            stars: pack.stars,
            repo_url: pack.repo_url.clone(),
            file_size: release.file_size,
            downloads: release.downloads,
            platform_scope: release.platform_scope,
            platforms: release.platforms.clone(),
            compatible_with_current_platform: compatible,
            manifest_value: release.manifest_value.clone(),
            manifest,
            readme,
            readme_url,
            release_notes: release.release_notes.clone(),
            signing_key_id: release.signing_key_id.clone(),
            asset_url: release.asset_url.clone(),
            expected_sha256: Some(release.sha256.clone()),
        })
    }

    /// Fetch a sibling `README*.md` file for a market or direct GitHub release.
    pub async fn fetch_release_readme_file(
        &self,
        release_id: &str,
        file_name: &str,
    ) -> Result<Option<(String, String)>, CapabilityCenterError> {
        let file_name = file_name.trim();
        if !is_safe_readme_filename(file_name) {
            return Err(CapabilityCenterError::IntegrityMismatch(
                "invalid README filename".into(),
            ));
        }
        let target_url = if let Some(encoded) = release_id.strip_prefix("gh:") {
            let (repo, tag, _asset_name) = decode_github_release_id(encoded)
                .ok_or(CapabilityCenterError::ReleaseUnavailable)?;
            format!("https://raw.githubusercontent.com/{repo}/{tag}/{file_name}")
        } else {
            let Some((pack_id, version)) = parse_registry_release_id(release_id) else {
                return Err(CapabilityCenterError::ReleaseUnavailable);
            };
            let outcome = self.get_index(false).await?;
            let (pack, _) = find_registry_release(&outcome.index, pack_id, version)
                .ok_or(CapabilityCenterError::ReleaseUnavailable)?;
            let Some(base_url) = pack.readme_url.as_deref() else {
                return Ok(None);
            };
            let Some(url) = sibling_readme_url(base_url, file_name) else {
                return Ok(None);
            };
            url
        };
        Ok(self
            .fetch_readme(&target_url)
            .await
            .map(|content| (target_url, content)))
    }

    pub async fn download_release(
        &self,
        detail: &ResolvedReleaseDetail,
    ) -> Result<Vec<u8>, CapabilityCenterError> {
        let cfg = self.inner.runtime_config.snapshot().capability_center;
        if let Some(sha256) = detail.expected_sha256.as_deref()
            && let Some(bytes) = self.read_cached_zip(sha256, detail.file_size).await
        {
            return Ok(bytes);
        }
        let (bytes, actual_sha256) = self
            .download_zip_with_fallback(
                &detail.asset_url,
                &cfg.mirror_base_url,
                Some(detail.file_size),
                detail.expected_sha256.as_deref(),
            )
            .await?;
        self.write_cached_zip(&actual_sha256, &bytes).await;
        Ok(bytes)
    }

    pub async fn inspect_github_repo(
        &self,
        raw_repo: &str,
        requested_tag: Option<&str>,
    ) -> Result<GithubRepoInspection, CapabilityCenterError> {
        let repo = normalize_github_repo(raw_repo).ok_or_else(|| {
            CapabilityCenterError::InvalidRequest(tron_i18n::Message::new(
                "capabilities.center.invalid_github_repo",
            ))
        })?;
        let cfg = self.inner.runtime_config.snapshot().capability_center;
        let repo_meta = self.fetch_github_repo_meta(&repo).await;
        let releases = self
            .list_github_releases(&repo, &cfg.mirror_base_url)
            .await?;
        if releases.is_empty() {
            return Err(CapabilityCenterError::InvalidRequest(
                tron_i18n::Message::new("capabilities.center.no_release_assets"),
            ));
        }

        let selected_tag = if let Some(tag) = requested_tag.map(str::trim).filter(|t| !t.is_empty())
        {
            if !is_safe_release_tag(tag) {
                return Err(CapabilityCenterError::InvalidRequest(
                    tron_i18n::Message::new("capabilities.center.invalid_request"),
                ));
            }
            releases
                .iter()
                .find(|r| r.tag == tag)
                .map(|r| r.tag.clone())
                .unwrap_or_else(|| tag.to_owned())
        } else {
            releases
                .iter()
                .find(|r| !r.prerelease)
                .unwrap_or(&releases[0])
                .tag
                .clone()
        };

        let mut selected = releases
            .iter()
            .find(|r| r.tag == selected_tag)
            .cloned()
            .ok_or_else(|| {
                CapabilityCenterError::InvalidRequest(tron_i18n::Message::new(
                    "capabilities.center.no_release_assets",
                ))
            })?;
        if selected.assets.is_none() {
            selected.assets = Some(
                self.fetch_expanded_assets(&repo, &selected.tag, &cfg.mirror_base_url)
                    .await?,
            );
        }
        let zip_assets: Vec<_> = selected
            .assets
            .unwrap_or_default()
            .into_iter()
            .filter(|asset| asset.name.to_ascii_lowercase().ends_with(".zip"))
            .collect();
        if zip_assets.is_empty() {
            return Err(CapabilityCenterError::InvalidRequest(
                tron_i18n::Message::new("capabilities.center.no_release_assets"),
            ));
        }

        let host = current_host_platform();
        let recommended_idx = pick_recommended_zip_index(&zip_assets, &host);
        let assets = zip_assets
            .into_iter()
            .enumerate()
            .map(|(idx, asset)| GithubReleaseAssetView {
                release_id: encode_github_release_id(&repo, &selected.tag, &asset.name),
                asset_name: asset.name,
                file_size: (asset.size > 0).then_some(asset.size),
                recommended: recommended_idx == Some(idx),
            })
            .collect();

        Ok(GithubRepoInspection {
            repo_url: format!("https://github.com/{repo}"),
            repo,
            description: repo_meta.as_ref().and_then(|m| m.description.clone()),
            stars: repo_meta.as_ref().and_then(|m| m.stars),
            selected_tag,
            tags: releases
                .into_iter()
                .map(|r| GithubReleaseTagView {
                    tag: r.tag,
                    version: r.version,
                    prerelease: r.prerelease,
                    published_at: r.published_at,
                })
                .collect(),
            assets,
        })
    }

    async fn resolve_github_release(
        &self,
        encoded: &str,
        locale: &str,
        pinned_sha256: Option<&str>,
        include_readme: bool,
    ) -> Result<ResolvedReleaseDetail, CapabilityCenterError> {
        if !include_readme
            && let Some(pinned) = pinned_sha256
            && is_hex_sha256(pinned)
        {
            let key = (encoded.to_owned(), pinned.to_ascii_lowercase());
            let cache = self.inner.github_release_cache.lock().await;
            if let Some(cached) = cache.get(&key)
                && cached.fetched_at.elapsed() < GITHUB_RELEASE_CACHE_TTL
            {
                let mut detail = cached.detail.clone();
                detail.readme = None;
                return Ok(detail);
            }
        }
        let (repo, tag, asset_name) =
            decode_github_release_id(encoded).ok_or(CapabilityCenterError::ReleaseUnavailable)?;
        let cfg = self.inner.runtime_config.snapshot().capability_center;
        let repo_meta = if include_readme {
            self.fetch_github_repo_meta(&repo).await
        } else {
            None
        };
        let release = self
            .fetch_github_release_by_tag(&repo, &tag, &cfg.mirror_base_url)
            .await?
            .ok_or(CapabilityCenterError::ReleaseUnavailable)?;
        let assets = match release.assets {
            Some(assets) => assets,
            None => {
                self.fetch_expanded_assets(&repo, &tag, &cfg.mirror_base_url)
                    .await?
            }
        };
        let asset = assets
            .iter()
            .find(|a| a.name == asset_name)
            .cloned()
            .ok_or(CapabilityCenterError::ReleaseUnavailable)?;
        if !is_repo_release_download_url(&asset.download_url, &repo) {
            return Err(CapabilityCenterError::IntegrityMismatch(
                "Release download URL does not belong to the selected GitHub repository".into(),
            ));
        }

        let mut expected_sha256 = asset.sha256.clone();
        if expected_sha256.is_none()
            && let Some(sums_asset) = assets
                .iter()
                .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS"))
        {
            expected_sha256 = self
                .fetch_sha256_from_sums(&sums_asset.download_url, &asset.name, &cfg.mirror_base_url)
                .await;
        }
        if let Some(pinned) = pinned_sha256 {
            if !is_hex_sha256(pinned) {
                return Err(CapabilityCenterError::IntegrityMismatch(
                    "Invalid pinned SHA-256 digest".into(),
                ));
            }
            if let Some(upstream) = expected_sha256.as_deref()
                && !upstream.eq_ignore_ascii_case(pinned)
            {
                return Err(CapabilityCenterError::IntegrityMismatch(
                    "Release archive digest changed since review".into(),
                ));
            }
            expected_sha256 = Some(pinned.to_ascii_lowercase());
        }

        let expected_size = (asset.size > 0).then_some(asset.size);
        let bytes = if let Some(sha) = expected_sha256.as_deref()
            && let Some(cached) = self
                .read_cached_zip_unbounded_size(sha, expected_size)
                .await
        {
            cached
        } else {
            let (downloaded, actual_sha) = self
                .download_zip_with_fallback(
                    &asset.download_url,
                    &cfg.mirror_base_url,
                    expected_size,
                    expected_sha256.as_deref(),
                )
                .await?;
            self.write_cached_zip(&actual_sha, &downloaded).await;
            expected_sha256 = Some(actual_sha);
            downloaded
        };

        let file_size = bytes.len() as u64;
        let prefer_zh = locale.to_ascii_lowercase().starts_with("zh");
        let extracted = tokio::task::spawn_blocking(move || extract_zip_metadata(&bytes, prefer_zh))
            .await
            .map_err(|_| CapabilityCenterError::StorageFailed)?
            .map_err(CapabilityCenterError::IntegrityMismatch)?;

        if is_reserved_official_pack_id(&extracted.manifest.id) && !is_official_repo(&repo) {
            return Err(CapabilityCenterError::IntegrityMismatch(
                "Reserved official pack namespace cannot be installed from a third-party repository"
                    .into(),
            ));
        }

        let (platform_scope, platforms) =
            derive_platform_metadata(&extracted.manifest.id, None, None, &extracted.manifest)
                .map_err(CapabilityCenterError::IntegrityMismatch)?;
        let compatible =
            is_compatible_with_host(platform_scope, &platforms, Some(&extracted.manifest));
        let owner = repo
            .split('/')
            .next()
            .unwrap_or("GitHub")
            .to_owned();
        let author = repo_meta
            .as_ref()
            .and_then(|m| m.owner.clone())
            .unwrap_or(owner);
        let description = repo_meta
            .as_ref()
            .and_then(|m| m.description.clone())
            .unwrap_or_else(|| format!("GitHub: {repo}"));
        let default_gh_readme_url = format!(
            "https://raw.githubusercontent.com/{repo}/{tag}/{}",
            if prefer_zh {
                "README.zh-CN.md"
            } else {
                "README.md"
            }
        );
        let (readme, readme_url) = if include_readme {
            match extracted.readme {
                Some(text) => (Some(text), Some(default_gh_readme_url)),
                None => {
                    let candidates = if prefer_zh {
                        [
                            format!("https://raw.githubusercontent.com/{repo}/{tag}/README.zh-CN.md"),
                            format!("https://raw.githubusercontent.com/{repo}/{tag}/README.md"),
                        ]
                    } else {
                        [
                            format!("https://raw.githubusercontent.com/{repo}/{tag}/README.md"),
                            format!("https://raw.githubusercontent.com/{repo}/{tag}/README.zh-CN.md"),
                        ]
                    };
                    let mut fetched = None;
                    for raw_url in candidates {
                        if let Some(text) = self.fetch_readme(&raw_url).await {
                            fetched = Some((text, raw_url));
                            break;
                        }
                    }
                    match fetched {
                        Some((text, raw_url)) => (Some(text), Some(raw_url)),
                        None => (None, Some(default_gh_readme_url)),
                    }
                }
            }
        } else {
            (None, Some(default_gh_readme_url))
        };

        let description = BTreeMap::from([("en".to_owned(), description)]);
        let detail = ResolvedReleaseDetail {
            pack_id: extracted.manifest.id.clone(),
            release_id: format!("gh:{encoded}"),
            name: extracted.manifest.name.clone(),
            description,
            author,
            version: extracted.manifest.version.to_string(),
            source: "third_party".into(),
            category: None,
            categories: Vec::new(),
            stars: repo_meta.as_ref().and_then(|m| m.stars),
            repo_url: format!("https://github.com/{repo}"),
            file_size,
            downloads: asset.downloads,
            platform_scope,
            platforms,
            compatible_with_current_platform: compatible,
            manifest_value: extracted.manifest_value,
            manifest: extracted.manifest,
            readme,
            readme_url,
            release_notes: release.body,
            signing_key_id: extracted.signing_key_id,
            asset_url: asset.download_url,
            expected_sha256,
        };
        if let Some(sha) = detail.expected_sha256.as_deref()
            && is_hex_sha256(sha)
        {
            let mut cache = self.inner.github_release_cache.lock().await;
            cache.retain(|_, entry| entry.fetched_at.elapsed() < GITHUB_RELEASE_CACHE_TTL);
            if cache.len() >= MAX_GITHUB_RELEASE_CACHE_ENTRIES
                && let Some(oldest) = cache
                    .iter()
                    .min_by_key(|(_, entry)| entry.fetched_at)
                    .map(|(k, _)| k.clone())
            {
                cache.remove(&oldest);
            }
            let mut cached_detail = detail.clone();
            cached_detail.readme = None;
            cache.insert(
                (encoded.to_owned(), sha.to_ascii_lowercase()),
                CachedGithubRelease {
                    fetched_at: Instant::now(),
                    detail: cached_detail,
                },
            );
        }
        Ok(detail)
    }

    async fn download_zip_with_fallback(
        &self,
        canonical_url: &str,
        mirror_base_url: &str,
        expected_size: Option<u64>,
        expected_sha256: Option<&str>,
    ) -> Result<(Vec<u8>, String), CapabilityCenterError> {
        let _permit = self
            .inner
            .download_semaphore
            .acquire()
            .await
            .map_err(|_| CapabilityCenterError::StorageFailed)?;
        let mut last_error: Option<CapabilityCenterError> = None;
        for candidate in candidate_urls(canonical_url, mirror_base_url) {
            let response = match self
                .inner
                .http_client
                .get(&candidate)
                .header(USER_AGENT, GITHUB_USER_AGENT)
                .send()
                .await
            {
                Ok(resp) => resp,
                Err(error) => {
                    tracing::warn!(url = %candidate, %error, "capability zip download failed");
                    last_error = Some(CapabilityCenterError::RemoteFailed(error.to_string()));
                    continue;
                }
            };
            if !response.status().is_success() {
                let status = response.status();
                tracing::warn!(url = %candidate, %status, "capability zip download returned non-success status");
                last_error = Some(CapabilityCenterError::RemoteFailed(format!("HTTP {status}")));
                continue;
            }
            if is_html_response(&response) {
                tracing::warn!(url = %candidate, "capability zip download returned HTML");
                last_error = Some(CapabilityCenterError::RemoteFailed(
                    "Unexpected HTML response when downloading capability archive".into(),
                ));
                continue;
            }
            if let Some(expected) = expected_size
                && let Some(content_len) = response.content_length()
                && content_len != expected
            {
                last_error = Some(CapabilityCenterError::IntegrityMismatch(format!(
                    "Expected {expected} bytes, server reported {content_len} bytes"
                )));
                continue;
            }
            let (bytes, actual_sha) =
                match read_zip_stream_and_hash(response, MAX_PACK_ZIP_BYTES).await {
                    Ok(res) => res,
                    Err(error) => {
                        last_error = Some(error);
                        continue;
                    }
                };
            if bytes.len() < 4 || &bytes[..2] != b"PK" {
                last_error = Some(CapabilityCenterError::IntegrityMismatch(
                    "Downloaded file is not a valid ZIP archive".into(),
                ));
                continue;
            }
            if let Some(expected) = expected_size
                && bytes.len() as u64 != expected
            {
                last_error = Some(CapabilityCenterError::IntegrityMismatch(format!(
                    "Downloaded size {} does not match expected {}",
                    bytes.len(),
                    expected
                )));
                continue;
            }
            if let Some(expected_hash) = expected_sha256
                && !actual_sha.eq_ignore_ascii_case(expected_hash)
            {
                last_error = Some(CapabilityCenterError::IntegrityMismatch(format!(
                    "SHA-256 mismatch: expected {expected_hash}, got {actual_sha}"
                )));
                continue;
            }
            return Ok((bytes, actual_sha));
        }
        Err(last_error.unwrap_or_else(|| {
            CapabilityCenterError::RemoteFailed("Failed to download capability archive".into())
        }))
    }

    async fn read_disk_index_cache(&self, registry_url: &str) -> Option<LoadedDiskIndexCache> {
        let path = self.index_cache_path();
        let expected = registry_url.to_owned();
        tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(path).ok()?;
            let cache: DiskIndexCache = serde_json::from_slice(&bytes).ok()?;
            if cache.registry_url != expected {
                return None;
            }
            let index = parse_and_validate_index(cache.raw_index_json.as_bytes()).ok()?;
            (index.schema_version == 1).then_some(LoadedDiskIndexCache {
                registry_url: cache.registry_url,
                etag: cache.etag,
                fetched_at_ms: cache.fetched_at_ms,
                raw_index_json: cache.raw_index_json,
                index,
            })
        })
        .await
        .ok()
        .flatten()
    }

    async fn write_disk_index_cache(&self, cache: &DiskIndexCache) {
        let path = self.index_cache_path();
        let Ok(bytes) = serde_json::to_vec(cache) else {
            return;
        };
        let _ = tokio::task::spawn_blocking(move || {
            use std::io::Write;
            let Some(parent) = path.parent() else {
                return;
            };
            if std::fs::create_dir_all(parent).is_err() {
                return;
            }
            if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent)
                && tmp.write_all(&bytes).is_ok()
            {
                let _ = tmp.persist(&path);
            }
        })
        .await;
    }

    async fn read_cached_zip(&self, expected_sha256: &str, expected_size: u64) -> Option<Vec<u8>> {
        self.read_cached_zip_unbounded_size(expected_sha256, Some(expected_size))
            .await
    }

    async fn read_cached_zip_unbounded_size(
        &self,
        expected_sha256: &str,
        expected_size: Option<u64>,
    ) -> Option<Vec<u8>> {
        if !is_hex_sha256(expected_sha256) {
            return None;
        }
        let path = self.zip_cache_path(&expected_sha256.to_ascii_lowercase());
        let expected_sha = expected_sha256.to_ascii_lowercase();
        tokio::task::spawn_blocking(move || {
            let bytes = std::fs::read(&path).ok()?;
            if bytes.len() > MAX_PACK_ZIP_BYTES {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            if let Some(size) = expected_size
                && bytes.len() as u64 != size
            {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            let actual = hex::encode(Sha256::digest(&bytes));
            if actual != expected_sha {
                let _ = std::fs::remove_file(&path);
                return None;
            }
            Some(bytes)
        })
        .await
        .ok()
        .flatten()
    }

    async fn write_cached_zip(&self, sha256: &str, bytes: &[u8]) {
        if !is_hex_sha256(sha256) {
            return;
        }
        let path = self.zip_cache_path(&sha256.to_ascii_lowercase());
        let bytes = bytes.to_vec();
        let cache_dir = self.inner.cache_dir.join("zip-cache");
        let _ = tokio::task::spawn_blocking(move || {
            use std::io::Write;
            if let Some(parent) = path.parent()
                && std::fs::create_dir_all(parent).is_ok()
                && let Ok(mut tmp) = tempfile::NamedTempFile::new_in(parent)
                && tmp.write_all(&bytes).is_ok()
            {
                let _ = tmp.persist(&path);
            }
            prune_zip_cache(&cache_dir, &path);
        })
        .await;
    }

    async fn fetch_github_repo_meta(&self, repo: &str) -> Option<GithubRepoMeta> {
        let url = format!("https://api.github.com/repos/{repo}");
        let response = self
            .inner
            .http_client
            .get(&url)
            .header(USER_AGENT, GITHUB_USER_AGENT)
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let bytes = read_limited_bytes(response, MAX_GITHUB_API_BYTES).await.ok()?;
        let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        Some(GithubRepoMeta {
            description: value
                .get("description")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            stars: value.get("stargazers_count").and_then(|v| v.as_u64()),
            owner: value
                .get("owner")
                .and_then(|o| o.get("login"))
                .and_then(|v| v.as_str())
                .map(str::to_owned),
        })
    }

    async fn list_github_releases(
        &self,
        repo: &str,
        mirror_base_url: &str,
    ) -> Result<Vec<GithubApiRelease>, CapabilityCenterError> {
        let api_url = format!("https://api.github.com/repos/{repo}/releases?per_page=20");
        match self
            .inner
            .http_client
            .get(&api_url)
            .header(USER_AGENT, GITHUB_USER_AGENT)
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
        {
            Ok(resp) if resp.status() == reqwest::StatusCode::NOT_FOUND => return Ok(vec![]),
            Ok(resp) if resp.status().is_success() => {
                if let Ok(bytes) = read_limited_bytes(resp, MAX_GITHUB_API_BYTES).await
                    && let Ok(items) = serde_json::from_slice::<Vec<serde_json::Value>>(&bytes)
                {
                    let mut parsed: Vec<_> = items
                        .iter()
                        .filter(|item| item.get("draft").and_then(|d| d.as_bool()) != Some(true))
                        .filter_map(normalize_github_api_release)
                        .collect();
                    parsed.sort_by(|a, b| compare_versions_desc(&a.version, &b.version));
                    return Ok(parsed);
                }
            }
            Ok(resp) => {
                tracing::warn!(repo, status = %resp.status(), "GitHub releases API failed; falling back to releases.atom");
            }
            Err(error) => {
                tracing::warn!(repo, %error, "GitHub releases API failed; falling back to releases.atom");
            }
        }

        let atom_url = format!("https://github.com/{repo}/releases.atom");
        let mut last_error = None;
        for candidate in candidate_urls(&atom_url, mirror_base_url) {
            let response = match self
                .inner
                .http_client
                .get(&candidate)
                .header(USER_AGENT, GITHUB_USER_AGENT)
                .header(ACCEPT, "application/atom+xml, application/xml, text/xml")
                .send()
                .await
            {
                Ok(resp) => resp,
                Err(error) => {
                    last_error = Some(CapabilityCenterError::RemoteFailed(error.to_string()));
                    continue;
                }
            };
            if response.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(vec![]);
            }
            if !response.status().is_success() || is_html_response(&response) {
                last_error = Some(CapabilityCenterError::RemoteFailed(format!(
                    "HTTP {}",
                    response.status()
                )));
                continue;
            }
            if let Ok(bytes) = read_limited_bytes(response, MAX_INDEX_JSON_BYTES).await
                && let Ok(xml) = String::from_utf8(bytes)
            {
                let mut releases = parse_github_releases_atom(&xml);
                releases.sort_by(|a, b| compare_versions_desc(&a.version, &b.version));
                return Ok(releases);
            }
        }
        Err(last_error.unwrap_or_else(|| {
            CapabilityCenterError::RemoteFailed("Failed to load GitHub releases".into())
        }))
    }

    async fn fetch_github_release_by_tag(
        &self,
        repo: &str,
        tag: &str,
        mirror_base_url: &str,
    ) -> Result<Option<GithubApiRelease>, CapabilityCenterError> {
        let api_url = format!(
            "https://api.github.com/repos/{repo}/releases/tags/{}",
            urlencoding_segment(tag)
        );
        if let Ok(resp) = self
            .inner
            .http_client
            .get(&api_url)
            .header(USER_AGENT, GITHUB_USER_AGENT)
            .header(ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .await
        {
            if resp.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if resp.status().is_success()
                && let Ok(bytes) = read_limited_bytes(resp, MAX_GITHUB_API_BYTES).await
                && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes)
            {
                if value.get("draft").and_then(|d| d.as_bool()) == Some(true) {
                    return Ok(None);
                }
                return Ok(normalize_github_api_release(&value));
            }
        }

        let assets = self
            .fetch_expanded_assets(repo, tag, mirror_base_url)
            .await?;
        if assets.is_empty() {
            return Ok(None);
        }
        Ok(Some(GithubApiRelease {
            tag: tag.to_owned(),
            version: normalize_version(tag).unwrap_or_else(|| tag.to_owned()),
            prerelease: false,
            published_at: None,
            body: None,
            assets: Some(assets),
        }))
    }

    async fn fetch_expanded_assets(
        &self,
        repo: &str,
        tag: &str,
        mirror_base_url: &str,
    ) -> Result<Vec<GithubApiAsset>, CapabilityCenterError> {
        let url = format!(
            "https://github.com/{repo}/releases/expanded_assets/{}",
            urlencoding_segment(tag)
        );
        let mut last_error = None;
        for candidate in candidate_urls(&url, mirror_base_url) {
            let response = match self
                .inner
                .http_client
                .get(&candidate)
                .header(USER_AGENT, GITHUB_USER_AGENT)
                .header(ACCEPT, "text/html,application/xhtml+xml")
                .send()
                .await
            {
                Ok(resp) => resp,
                Err(error) => {
                    last_error = Some(CapabilityCenterError::RemoteFailed(error.to_string()));
                    continue;
                }
            };
            if response.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(vec![]);
            }
            if !response.status().is_success() {
                last_error = Some(CapabilityCenterError::RemoteFailed(format!(
                    "HTTP {}",
                    response.status()
                )));
                continue;
            }
            if let Ok(bytes) = read_limited_bytes(response, 4 * 1024 * 1024).await
                && let Ok(html) = String::from_utf8(bytes)
            {
                return Ok(parse_expanded_assets_html(&html, repo, mirror_base_url));
            }
        }
        Err(last_error.unwrap_or_else(|| {
            CapabilityCenterError::RemoteFailed("Failed to load release assets".into())
        }))
    }

    async fn fetch_sha256_from_sums(
        &self,
        sums_url: &str,
        asset_name: &str,
        mirror_base_url: &str,
    ) -> Option<String> {
        for candidate in candidate_urls(sums_url, mirror_base_url) {
            let Ok(resp) = self
                .inner
                .http_client
                .get(&candidate)
                .header(USER_AGENT, GITHUB_USER_AGENT)
                .send()
                .await
            else {
                continue;
            };
            if !resp.status().is_success() || is_html_response(&resp) {
                continue;
            }
            if let Ok(bytes) = read_limited_bytes(resp, 256 * 1024).await
                && let Ok(text) = String::from_utf8(bytes)
            {
                let sums = parse_sha256_sums(&text);
                if let Some(hash) = sums.get(asset_name) {
                    return Some(hash.clone());
                }
            }
        }
        None
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRegistryIndex {
    schema_version: u32,
    #[serde(default)]
    generated_at: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    packs: Vec<RawRegistryPack>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRegistryPack {
    pack_id: String,
    name: String,
    #[serde(default)]
    description: LocalizedTextMap,
    repo: String,
    source: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    categories: Vec<String>,
    #[serde(default)]
    author: String,
    #[serde(default)]
    stars: Option<u64>,
    #[serde(default)]
    readme_url: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(default)]
    runtime: Option<String>,
    #[serde(default)]
    platform_scope: Option<PlatformScope>,
    #[serde(default)]
    platforms: Option<Vec<PlatformTarget>>,
    #[serde(default)]
    releases: Vec<RawRegistryRelease>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawRegistryRelease {
    version: String,
    tag: String,
    asset_name: String,
    asset_url: String,
    sha256: String,
    file_size: u64,
    #[serde(default)]
    downloads: Option<u64>,
    #[serde(default)]
    release_notes: Option<String>,
    #[serde(default)]
    signing_key_id: Option<String>,
    #[serde(default)]
    platform_scope: Option<PlatformScope>,
    #[serde(default)]
    platforms: Option<Vec<PlatformTarget>>,
    manifest: serde_json::Value,
}

fn normalize_pack_categories(
    raw_category: Option<String>,
    raw_categories: Vec<String>,
) -> (Option<String>, Vec<String>) {
    let mut categories = Vec::new();
    for item in raw_categories {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !categories.iter().any(|existing: &String| existing == trimmed) {
            categories.push(trimmed.to_owned());
        }
    }
    let category = raw_category
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty());
    if let Some(ref primary) = category
        && !categories.iter().any(|existing| existing == primary)
    {
        categories.insert(0, primary.clone());
    }
    let primary = category.or_else(|| categories.first().cloned());
    (primary, categories)
}

fn parse_and_validate_index(bytes: &[u8]) -> Result<RegistryIndex, CapabilityCenterError> {
    let raw: RawRegistryIndex = serde_json::from_slice(bytes)
        .map_err(|e| CapabilityCenterError::RemoteFailed(format!("Invalid index JSON: {e}")))?;
    if raw.schema_version != 1 {
        return Err(CapabilityCenterError::RemoteFailed(format!(
            "Unsupported registry schemaVersion {}",
            raw.schema_version
        )));
    }
    let mut packs = Vec::new();
    let mut seen_pack_ids = std::collections::HashSet::new();
    for raw_pack in raw.packs {
        if eliteforge_agent_capability_runtime::validate_id(&raw_pack.pack_id).is_err() {
            tracing::warn!(pack_id = %raw_pack.pack_id, "skipping registry pack with invalid packId");
            continue;
        }
        if !matches!(raw_pack.source.as_str(), "official" | "third_party") {
            tracing::warn!(pack_id = %raw_pack.pack_id, source = %raw_pack.source, "skipping registry pack with unsupported source");
            continue;
        }
        let Some(repo) = normalize_github_repo(&raw_pack.repo) else {
            tracing::warn!(pack_id = %raw_pack.pack_id, repo = %raw_pack.repo, "skipping registry pack with invalid repo");
            continue;
        };
        if raw_pack.source == "official" && !is_official_repo(&repo) {
            tracing::warn!(pack_id = %raw_pack.pack_id, repo = %repo, "skipping official pack pointing to non-official repository");
            continue;
        }
        if is_reserved_official_pack_id(&raw_pack.pack_id)
            && (raw_pack.source != "official" || !is_official_repo(&repo))
        {
            tracing::warn!(pack_id = %raw_pack.pack_id, repo = %repo, "skipping non-official pack claiming reserved official namespace");
            continue;
        }
        if !seen_pack_ids.insert(raw_pack.pack_id.clone()) {
            tracing::warn!(pack_id = %raw_pack.pack_id, "skipping duplicate packId in registry");
            continue;
        }
        let readme_url = raw_pack
            .readme_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && is_repo_raw_url(s, &repo))
            .map(str::to_owned);

        let mut releases = Vec::new();
        let mut seen_versions = std::collections::HashSet::new();
        for raw_rel in raw_pack.releases {
            if !seen_versions.insert(raw_rel.version.clone()) {
                continue;
            }
            if !is_safe_release_tag(&raw_rel.tag) || !is_safe_asset_name(&raw_rel.asset_name) {
                tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, "skipping release with invalid tag or assetName");
                continue;
            }
            if raw_rel.file_size == 0 || raw_rel.file_size > MAX_PACK_ZIP_BYTES as u64 {
                tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, "skipping release with invalid fileSize");
                continue;
            }
            if !is_hex_sha256(&raw_rel.sha256) {
                tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, "skipping release with invalid sha256");
                continue;
            }
            if !is_repo_release_download_url(&raw_rel.asset_url, &repo)
                || !raw_rel.asset_url.to_ascii_lowercase().ends_with(".zip")
            {
                tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, url = %raw_rel.asset_url, "skipping release with untrusted assetUrl");
                continue;
            }
            let manifest: CapabilityPackManifest =
                match serde_json::from_value(raw_rel.manifest.clone()) {
                    Ok(m) => m,
                    Err(error) => {
                        tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, %error, "skipping release with invalid manifest");
                        continue;
                    }
                };
            if let Err(error) = manifest.validate() {
                tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, %error, "skipping release whose manifest failed validation");
                continue;
            }
            if manifest.id != raw_pack.pack_id || manifest.version.to_string() != raw_rel.version {
                tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, "skipping release with mismatched manifest id/version");
                continue;
            }
            let (platform_scope, platforms) = match derive_platform_metadata(
                &raw_pack.pack_id,
                raw_rel.platform_scope.or(raw_pack.platform_scope),
                raw_rel
                    .platforms
                    .clone()
                    .or_else(|| raw_pack.platforms.clone()),
                &manifest,
            ) {
                Ok(meta) => meta,
                Err(error) => {
                    tracing::warn!(pack_id = %raw_pack.pack_id, version = %raw_rel.version, %error, "skipping release with inconsistent platform declaration");
                    continue;
                }
            };
            releases.push(RegistryRelease {
                release_id: format!("reg:{}@{}", raw_pack.pack_id, raw_rel.version),
                version: raw_rel.version,
                tag: raw_rel.tag,
                asset_name: raw_rel.asset_name,
                asset_url: raw_rel.asset_url,
                sha256: raw_rel.sha256.to_ascii_lowercase(),
                file_size: raw_rel.file_size,
                downloads: raw_rel.downloads,
                release_notes: raw_rel.release_notes,
                signing_key_id: raw_rel.signing_key_id,
                platform_scope,
                platforms,
                manifest_value: raw_rel.manifest,
                parsed_manifest: Some(manifest),
            });
        }
        if releases.is_empty() {
            continue;
        }
        releases.sort_by(|a, b| compare_versions_desc(&a.version, &b.version));
        let latest = &releases[0];
        let pack_scope = raw_pack.platform_scope.unwrap_or(latest.platform_scope);
        let pack_platforms = raw_pack
            .platforms
            .filter(|p| !p.is_empty() || pack_scope == PlatformScope::Universal)
            .unwrap_or_else(|| latest.platforms.clone());
        let author = if raw_pack.author.trim().is_empty() {
            repo.split('/').next().unwrap_or("GitHub").to_owned()
        } else {
            raw_pack.author.trim().to_owned()
        };
        let (category, categories) =
            normalize_pack_categories(raw_pack.category, raw_pack.categories);

        packs.push(RegistryPack {
            pack_id: raw_pack.pack_id,
            name: raw_pack.name,
            description: raw_pack.description,
            repo_url: format!("https://github.com/{repo}"),
            repo,
            source: raw_pack.source,
            category,
            categories,
            author,
            stars: raw_pack.stars,
            readme_url,
            platform: raw_pack
                .platform
                .or_else(|| latest.parsed_manifest.as_ref().and_then(|m| m.platform.clone())),
            runtime: raw_pack.runtime.or_else(|| {
                latest
                    .parsed_manifest
                    .as_ref()
                    .and_then(|m| m.runtime)
                    .map(|runtime| runtime_kind_label(runtime).to_owned())
            }),
            platform_scope: pack_scope,
            platforms: pack_platforms,
            releases,
        });
    }

    Ok(RegistryIndex {
        schema_version: raw.schema_version,
        generated_at: raw.generated_at,
        categories: raw
            .categories
            .into_iter()
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty())
            .collect(),
        packs,
    })
}

pub fn derive_platform_metadata(
    pack_id: &str,
    declared_scope: Option<PlatformScope>,
    declared_platforms: Option<Vec<PlatformTarget>>,
    manifest: &CapabilityPackManifest,
) -> Result<(PlatformScope, Vec<PlatformTarget>), String> {
    if let (Some(platform), Some(runtime)) = (manifest.platform.as_deref(), manifest.runtime) {
        return match runtime {
            PackRuntimeKind::Declarative | PackRuntimeKind::Wasm => {
                if platform != "any" {
                    return Err(format!(
                        "{} packs require platform: any",
                        if runtime == PackRuntimeKind::Wasm {
                            "wasm"
                        } else {
                            "declarative"
                        }
                    ));
                }
                if declared_scope == Some(PlatformScope::PlatformSpecific) {
                    return Err("platform: any pack cannot declare platform_specific".into());
                }
                if declared_platforms.is_some_and(|p| !p.is_empty()) {
                    return Err("platform: any pack cannot declare platforms".into());
                }
                Ok((PlatformScope::Universal, vec![]))
            }
            PackRuntimeKind::Native => {
                if declared_scope == Some(PlatformScope::Universal) {
                    return Err("native pack cannot declare universal".into());
                }
                if platform == "any" {
                    return Err("native packs require a concrete <os>-<arch> platform".into());
                }
                let (os, arch) = platform
                    .split_once('-')
                    .ok_or_else(|| format!("invalid native platform `{platform}`"))?;
                if !matches!(os, "macos" | "windows" | "linux" | "wsl")
                    || arch.trim().is_empty()
                {
                    return Err(format!("invalid native platform `{platform}`"));
                }
                // WSL runs Linux binaries, so its compatibility platformKey is
                // `{arch}-linux` while the tier platform stays `wsl-{arch}`.
                let runtime_os = if os == "wsl" { "linux" } else { os };
                let target = PlatformTarget {
                    os: os.to_owned(),
                    arch: arch.to_owned(),
                    platform_key: format!("{arch}-{runtime_os}"),
                };
                let backend = manifest
                    .backend
                    .as_ref()
                    .ok_or_else(|| "native pack requires a native backend entrypoint".to_owned())?;
                if backend.native_executable(&target.platform_key).is_none()
                    && backend.native_executable("native").is_none()
                {
                    return Err(format!(
                        "platform `{platform}` does not match manifest backend.executables"
                    ));
                }
                if let Some(declared) = declared_platforms.filter(|p| !p.is_empty())
                    && !declared.iter().any(|item| {
                        item.os == target.os
                            && item.arch == target.arch
                            && item.platform_key == target.platform_key
                    })
                {
                    return Err(format!(
                        "declared platforms do not include manifest platform `{platform}`"
                    ));
                }
                Ok((PlatformScope::PlatformSpecific, vec![target]))
            }
        };
    }
    match &manifest.backend {
        None => {
            if declared_scope == Some(PlatformScope::PlatformSpecific) {
                return Err("universal pack without backend cannot declare platform_specific".into());
            }
            if declared_platforms.is_some_and(|p| !p.is_empty()) {
                return Err("universal pack without backend cannot declare platforms".into());
            }
            Ok((PlatformScope::Universal, vec![]))
        }
        Some(BackendEntrypoint::Wasm { .. }) => {
            Err("a wasm backend requires platform: any and runtime: wasm".into())
        }
        Some(backend) => {
            let executables = backend
                .executables()
                .ok_or_else(|| "native pack requires executable paths".to_owned())?;
            if declared_scope == Some(PlatformScope::Universal) {
                return Err("pack with native backend cannot declare universal".into());
            }
            let targets = match declared_platforms.filter(|p| !p.is_empty()) {
                Some(targets) => {
                    for target in &targets {
                        if !matches!(target.os.as_str(), "macos" | "windows" | "linux" | "wsl")
                            || target.arch.trim().is_empty()
                            || (!executables.contains_key(&target.platform_key)
                                && !executables.contains_key("native"))
                        {
                            return Err(format!(
                                "declared platform `{}` ({}-{}) does not match manifest backend.executables",
                                target.platform_key, target.os, target.arch
                            ));
                        }
                    }
                    targets
                }
                None => {
                    let is_wsl_pack = pack_id.contains(".wsl-") || pack_id.contains(".wsl.");
                    executables
                        .keys()
                        .filter_map(|key| {
                            let (arch, raw_os) = key.split_once('-')?;
                            let os = if raw_os == "linux" && is_wsl_pack {
                                "wsl"
                            } else {
                                raw_os
                            };
                            Some(PlatformTarget {
                                os: os.to_owned(),
                                arch: arch.to_owned(),
                                platform_key: key.clone(),
                            })
                        })
                        .collect()
                }
            };
            if targets.is_empty() {
                return Err("platform_specific pack resolved zero platforms".into());
            }
            Ok((PlatformScope::PlatformSpecific, targets))
        }
    }
}

/// Stable wire label of a manifest runtime kind (`declarative`/`wasm`/`native`).
pub fn runtime_kind_label(runtime: PackRuntimeKind) -> &'static str {
    match runtime {
        PackRuntimeKind::Declarative => "declarative",
        PackRuntimeKind::Wasm => "wasm",
        PackRuntimeKind::Native => "native",
    }
}

/// Best-effort three-tier labels for UI presentation. Explicit manifest
/// declarations win; legacy manifests are projected from their backend/scope.
pub fn derive_tier_labels(
    manifest: &CapabilityPackManifest,
    scope: PlatformScope,
    platforms: &[PlatformTarget],
) -> (Option<String>, Option<String>) {
    let platform = manifest.platform.clone().or_else(|| match scope {
        PlatformScope::Universal => Some("any".to_owned()),
        PlatformScope::PlatformSpecific => platforms
            .first()
            .map(|target| format!("{}-{}", target.os, target.arch)),
    });
    let runtime = manifest
        .runtime
        .map(runtime_kind_label)
        .map(str::to_owned)
        .or_else(|| match &manifest.backend {
            Some(BackendEntrypoint::Native { .. }) => Some("native".to_owned()),
            Some(BackendEntrypoint::Wasm { .. }) => Some("wasm".to_owned()),
            None => None,
        });
    (platform, runtime)
}

fn find_registry_release<'a>(
    index: &'a RegistryIndex,
    pack_id: &str,
    version: &str,
) -> Option<(&'a RegistryPack, &'a RegistryRelease)> {
    let pack = index.packs.iter().find(|p| p.pack_id == pack_id)?;
    let release = pack.releases.iter().find(|r| r.version == version)?;
    Some((pack, release))
}

fn is_safe_readme_filename(name: &str) -> bool {
    let name = name.trim();
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.starts_with('.')
    {
        return false;
    }
    let lower = name.to_ascii_lowercase();
    lower.starts_with("readme") && lower.ends_with(".md")
}

fn sibling_readme_url(base_url: &str, file_name: &str) -> Option<String> {
    if !is_safe_readme_filename(file_name) {
        return None;
    }
    let trimmed = base_url.split(['?', '#']).next()?;
    let (dir, _) = trimmed.rsplit_once('/')?;
    if !dir.starts_with("https://raw.githubusercontent.com/") {
        return None;
    }
    Some(format!("{dir}/{file_name}"))
}

fn parse_registry_release_id(id: &str) -> Option<(&str, &str)> {
    let rest = id.strip_prefix("reg:")?;
    let (pack_id, version) = rest.rsplit_once('@')?;
    (!pack_id.is_empty() && !version.is_empty()).then_some((pack_id, version))
}

fn encode_github_release_id(repo: &str, tag: &str, asset_name: &str) -> String {
    let payload = format!("{repo}\n{tag}\n{asset_name}");
    format!("gh:{}", URL_SAFE_NO_PAD.encode(payload.as_bytes()))
}

fn decode_github_release_id(encoded: &str) -> Option<(String, String, String)> {
    if encoded.is_empty() || encoded.len() > 2048 {
        return None;
    }
    let raw = URL_SAFE_NO_PAD.decode(encoded).ok()?;
    let text = String::from_utf8(raw).ok()?;
    let mut lines = text.splitn(3, '\n');
    let repo = normalize_github_repo(lines.next()?)?;
    let tag = lines.next()?.trim().to_owned();
    let asset_name = lines.next()?.trim().to_owned();
    if !is_safe_release_tag(&tag) || !is_safe_asset_name(&asset_name) {
        return None;
    }
    Some((repo, tag, asset_name))
}

fn is_safe_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 256
        && !matches!(tag, "." | "..")
        && !tag.split('/').any(|seg| matches!(seg, "" | "." | ".."))
        && !tag
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || matches!(b, b'\\' | b'?' | b'#'))
}

fn is_safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !matches!(name, "." | "..")
        && !name
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || matches!(b, b'/' | b'\\' | b'?' | b'#'))
}

fn is_official_repo(repo: &str) -> bool {
    repo.split_once('/').is_some_and(|(owner, _)| {
        OFFICIAL_GITHUB_OWNERS
            .iter()
            .any(|allowed| owner.eq_ignore_ascii_case(allowed))
    })
}

fn is_reserved_official_pack_id(pack_id: &str) -> bool {
    let lower = pack_id.to_ascii_lowercase();
    lower == "tron"
        || lower.starts_with("tron.")
        || lower == "framework"
        || lower.starts_with("framework.")
}

pub fn normalize_github_repo(input: &str) -> Option<String> {
    let trimmed = input.trim().trim_end_matches('/').trim_end_matches(".git");
    if is_valid_owner_repo(trimmed) {
        return Some(trimmed.to_owned());
    }
    let url = reqwest::Url::parse(trimmed).ok()?;
    if !matches!(url.scheme(), "https" | "http") {
        return None;
    }
    if !matches!(
        url.host_str().map(|h| h.to_ascii_lowercase()).as_deref(),
        Some("github.com")
    ) {
        return None;
    }
    let segments: Vec<_> = url.path_segments()?.filter(|s| !s.is_empty()).collect();
    if segments.len() < 2 {
        return None;
    }
    let candidate = format!("{}/{}", segments[0], segments[1].trim_end_matches(".git"));
    is_valid_owner_repo(&candidate).then_some(candidate)
}

fn is_valid_owner_repo(value: &str) -> bool {
    let Some((owner, repo)) = value.split_once('/') else {
        return false;
    };
    if owner.is_empty()
        || owner.len() > 39
        || owner.starts_with('-')
        || owner.ends_with('-')
        || !owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return false;
    }
    if repo.is_empty()
        || repo.len() > 100
        || repo.contains('/')
        || matches!(repo, "." | "..")
        || !repo
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return false;
    }
    true
}

fn is_repo_release_download_url(raw: &str, repo: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else {
        return false;
    };
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let Some(segments) = url.path_segments().map(|s| s.collect::<Vec<_>>()) else {
        return false;
    };
    segments.len() >= 5
        && format!("{}/{}", segments[0], segments[1]).eq_ignore_ascii_case(repo)
        && segments[2] == "releases"
        && segments[3] == "download"
}

fn is_repo_raw_url(raw: &str, repo: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw.trim()) else {
        return false;
    };
    if url.scheme() != "https"
        || url.host_str() != Some("raw.githubusercontent.com")
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return false;
    }
    let Some(segments) = url.path_segments().map(|s| s.collect::<Vec<_>>()) else {
        return false;
    };
    segments.len() >= 4
        && format!("{}/{}", segments[0], segments[1]).eq_ignore_ascii_case(repo)
}

fn is_url_allowed_with_config(
    url: &reqwest::Url,
    cfg: &crate::config::CapabilityCenterConfig,
) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || crate::config::is_forbidden_ip_host(url)
    {
        return false;
    }
    if url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && ALLOWED_GITHUB_HOSTS
            .iter()
            .any(|allowed| host.eq_ignore_ascii_case(allowed))
    {
        return true;
    }
    for configured in [&cfg.registry_url, &cfg.mirror_base_url] {
        if configured.is_empty() {
            continue;
        }
        if let Ok(parsed) = reqwest::Url::parse(configured)
            && url.scheme() == parsed.scheme()
            && url.port_or_known_default() == parsed.port_or_known_default()
            && let Some(allowed_host) = parsed.host_str()
            && host.eq_ignore_ascii_case(allowed_host)
        {
            return true;
        }
    }
    false
}

fn candidate_urls(canonical_url: &str, mirror_base_url: &str) -> Vec<String> {
    let mirror = mirror_base_url.trim().trim_end_matches('/');
    if mirror.is_empty() {
        return vec![canonical_url.to_owned()];
    }
    let is_github_public_host = reqwest::Url::parse(canonical_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .is_some_and(|h| matches!(h.as_str(), "github.com" | "raw.githubusercontent.com"));
    if is_github_public_host {
        vec![format!("{mirror}/{canonical_url}"), canonical_url.to_owned()]
    } else {
        vec![canonical_url.to_owned()]
    }
}

fn is_html_response(response: &reqwest::Response) -> bool {
    response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("text/html"))
}

async fn read_limited_bytes(
    response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, CapabilityCenterError> {
    if let Some(len) = response.content_length()
        && len as usize > limit
    {
        return Err(CapabilityCenterError::RemoteFailed(format!(
            "Response exceeds size limit of {limit} bytes"
        )));
    }
    let mut stream = response.bytes_stream();
    let mut buf = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| CapabilityCenterError::RemoteFailed(e.to_string()))?;
        if buf.len().saturating_add(chunk.len()) > limit {
            return Err(CapabilityCenterError::RemoteFailed(format!(
                "Response exceeds size limit of {limit} bytes"
            )));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

async fn read_zip_stream_and_hash(
    response: reqwest::Response,
    limit: usize,
) -> Result<(Vec<u8>, String), CapabilityCenterError> {
    if let Some(len) = response.content_length()
        && len as usize > limit
    {
        return Err(CapabilityCenterError::IntegrityMismatch(format!(
            "Archive exceeds {limit} bytes"
        )));
    }
    let mut stream = response.bytes_stream();
    let mut buf = Vec::new();
    let mut hasher = Sha256::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| CapabilityCenterError::RemoteFailed(e.to_string()))?;
        if buf.len().saturating_add(chunk.len()) > limit {
            return Err(CapabilityCenterError::IntegrityMismatch(format!(
                "Archive exceeds {limit} bytes"
            )));
        }
        hasher.update(&chunk);
        buf.extend_from_slice(&chunk);
    }
    Ok((buf, hex::encode(hasher.finalize())))
}

fn disk_cache_fresh(fetched_at_ms: i64, ttl_seconds: u64) -> bool {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let age_ms = now_ms.saturating_sub(fetched_at_ms);
    age_ms >= 0 && (age_ms as u64) < ttl_seconds.saturating_mul(1000)
}

/// Rebuild the in-memory cache entry while keeping the original fetch age, so
/// the TTL expires when the on-disk cache does instead of restarting.
fn memory_cache_from_disk(disk: &LoadedDiskIndexCache) -> MemoryIndexCache {
    let now_ms = chrono::Utc::now().timestamp_millis();
    let age_ms = now_ms.saturating_sub(disk.fetched_at_ms).max(0) as u64;
    MemoryIndexCache {
        registry_url: disk.registry_url.clone(),
        etag: disk.etag.clone(),
        fetched_at: Instant::now()
            .checked_sub(Duration::from_millis(age_ms))
            .unwrap_or_else(Instant::now),
        raw_index_json: disk.raw_index_json.clone(),
        index: Arc::new(disk.index.clone()),
    }
}

pub fn is_hex_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn compare_versions_desc(a: &str, b: &str) -> std::cmp::Ordering {
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(left), Ok(right)) => right.cmp_precedence(&left),
        _ => b.cmp(a),
    }
}

fn normalize_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_owned())
}

fn urlencoding_segment(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(*byte as char);
        } else {
            encoded.push('%');
            encoded.push(char::from_digit((byte >> 4) as u32, 16).unwrap().to_ascii_uppercase());
            encoded.push(char::from_digit((byte & 0x0F) as u32, 16).unwrap().to_ascii_uppercase());
        }
    }
    encoded
}

struct GithubRepoMeta {
    description: Option<String>,
    stars: Option<u64>,
    owner: Option<String>,
}

#[derive(Clone)]
struct GithubApiRelease {
    tag: String,
    version: String,
    prerelease: bool,
    published_at: Option<String>,
    body: Option<String>,
    assets: Option<Vec<GithubApiAsset>>,
}

#[derive(Clone)]
struct GithubApiAsset {
    name: String,
    download_url: String,
    size: u64,
    sha256: Option<String>,
    downloads: Option<u64>,
}

fn normalize_github_api_release(value: &serde_json::Value) -> Option<GithubApiRelease> {
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_owned();
    let version = normalize_version(&tag).unwrap_or_else(|| tag.clone());
    let assets = value
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|asset| {
                    let name = asset
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?
                        .to_owned();
                    let download_url = asset
                        .get("browser_download_url")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())?
                        .to_owned();
                    let sha256 = asset
                        .get("digest")
                        .and_then(|v| v.as_str())
                        .and_then(|d| d.trim().strip_prefix("sha256:"))
                        .filter(|h| is_hex_sha256(h))
                        .map(|h| h.to_ascii_lowercase());
                    Some(GithubApiAsset {
                        name,
                        download_url,
                        size: asset.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                        sha256,
                        downloads: asset.get("download_count").and_then(|v| v.as_u64()),
                    })
                })
                .collect()
        });
    Some(GithubApiRelease {
        tag,
        version,
        prerelease: value
            .get("prerelease")
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        published_at: value
            .get("published_at")
            .or_else(|| value.get("created_at"))
            .and_then(|v| v.as_str())
            .map(str::to_owned),
        body: value
            .get("body")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        assets,
    })
}

fn parse_github_releases_atom(xml: &str) -> Vec<GithubApiRelease> {
    static ENTRY_RE: OnceLock<Regex> = OnceLock::new();
    static LINK_RE: OnceLock<Regex> = OnceLock::new();
    static UPDATED_RE: OnceLock<Regex> = OnceLock::new();
    let entry_re = ENTRY_RE.get_or_init(|| Regex::new(r"(?is)<entry\b[^>]*>(.*?)</entry>").unwrap());
    let link_re = LINK_RE.get_or_init(|| {
        Regex::new(r#"(?is)<link\b[^>]*href=["'][^"']*?/releases/tag/([^"'/?#]+)["'][^>]*>"#)
            .unwrap()
    });
    let updated_re =
        UPDATED_RE.get_or_init(|| Regex::new(r"(?is)<updated\b[^>]*>(.*?)</updated>").unwrap());

    let mut seen = std::collections::HashSet::new();
    let mut releases = Vec::new();
    for cap in entry_re.captures_iter(xml) {
        let entry = &cap[1];
        let Some(link) = link_re.captures(entry) else {
            continue;
        };
        let raw_tag = link[1].trim();
        let tag = percent_decode(raw_tag);
        if tag.is_empty() || !seen.insert(tag.clone()) {
            continue;
        }
        let version = normalize_version(&tag).unwrap_or_else(|| tag.clone());
        let published_at = updated_re
            .captures(entry)
            .map(|m| m[1].trim().to_owned())
            .filter(|s| !s.is_empty());
        releases.push(GithubApiRelease {
            tag,
            version,
            prerelease: false,
            published_at,
            body: None,
            assets: None,
        });
    }
    releases
}

fn parse_expanded_assets_html(
    html: &str,
    repo: &str,
    mirror_base_url: &str,
) -> Vec<GithubApiAsset> {
    static HREF_RE: OnceLock<Regex> = OnceLock::new();
    let href_re = HREF_RE
        .get_or_init(|| Regex::new(r#"(?is)href=["']([^"']*?/releases/download/[^"']+)["']"#).unwrap());
    let mirror = mirror_base_url.trim().trim_end_matches('/');
    let mut seen = std::collections::HashSet::new();
    let mut assets = Vec::new();
    for cap in href_re.captures_iter(html) {
        let mut raw_href = cap[1].replace("&amp;", "&");
        if !mirror.is_empty()
            && let Some(stripped) = raw_href.strip_prefix(mirror)
            && stripped.starts_with('/')
        {
            raw_href = stripped[1..].to_owned();
        }
        if let Some(pos) = raw_href.find("https://github.com/") {
            raw_href = raw_href[pos..].to_owned();
        }
        let full = if raw_href.starts_with("http://") || raw_href.starts_with("https://") {
            raw_href
        } else if raw_href.starts_with('/') {
            format!("https://github.com{raw_href}")
        } else {
            continue;
        };
        if !is_repo_release_download_url(&full, repo) {
            continue;
        }
        let Some(name) = full
            .split('/')
            .next_back()
            .map(|s| s.split(['?', '#']).next().unwrap_or(s))
            .map(percent_decode)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(name.clone()) {
            continue;
        }
        assets.push(GithubApiAsset {
            name,
            download_url: full,
            size: 0,
            sha256: None,
            downloads: None,
        });
    }
    assets
}

fn parse_sha256_sums(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.trim().splitn(2, char::is_whitespace);
        let Some(hash) = parts.next().map(str::trim) else {
            continue;
        };
        let Some(file) = parts.next().map(|s| s.trim().trim_start_matches('*').trim_start_matches("./")) else {
            continue;
        };
        if is_hex_sha256(hash) && !file.is_empty() {
            let normalized = hash.to_ascii_lowercase();
            map.insert(file.to_owned(), normalized.clone());
            if let Some(base) = Path::new(file).file_name().and_then(|b| b.to_str()) {
                map.insert(base.to_owned(), normalized);
            }
        }
    }
    map
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while idx < bytes.len() {
        if bytes[idx] == b'%'
            && idx + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[idx + 1] as char).to_digit(16),
                (bytes[idx + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            idx += 3;
            continue;
        }
        out.push(bytes[idx]);
        idx += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| raw.to_owned())
}

fn prune_zip_cache(cache_dir: &Path, keep: &Path) {
    const MAX_CACHED_ZIPS: usize = 8;
    const MAX_AGE_SECS: u64 = 24 * 60 * 60;
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path == keep {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        let expired = now
            .duration_since(modified)
            .is_ok_and(|age| age.as_secs() > MAX_AGE_SECS);
        if expired || path.extension().is_some_and(|ext| ext == "tmp") {
            let _ = std::fs::remove_file(path);
        } else {
            files.push((modified, path));
        }
    }
    if files.len() >= MAX_CACHED_ZIPS {
        files.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        for (_, path) in files.into_iter().skip(MAX_CACHED_ZIPS - 1) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn pick_recommended_zip_index(assets: &[GithubApiAsset], host: &HostPlatform) -> Option<usize> {
    if assets.len() == 1 {
        return Some(0);
    }
    let mut best: Option<(i32, usize)> = None;
    for (idx, asset) in assets.iter().enumerate() {
        let lower = asset.name.to_ascii_lowercase();
        let mut score = 0i32;
        let has_wsl = contains_token(&lower, "wsl") || contains_token(&lower, "wsl2");
        let has_win = contains_token(&lower, "windows") || contains_token(&lower, "win32") || contains_token(&lower, "win64");
        let has_mac = contains_token(&lower, "macos") || contains_token(&lower, "darwin") || contains_token(&lower, "osx");
        let has_linux = contains_token(&lower, "linux");
        let has_arm64 = contains_token(&lower, "arm64") || contains_token(&lower, "aarch64");
        let has_x64 = contains_token(&lower, "x86_64") || contains_token(&lower, "x64") || contains_token(&lower, "amd64");

        let os_conflict = match host.os {
            "macos" => has_win || has_linux || has_wsl,
            "windows" => has_mac || has_linux || has_wsl,
            "wsl" => has_mac || has_win || (has_linux && !has_wsl),
            _ => has_mac || has_win || has_wsl,
        };
        if os_conflict {
            continue;
        }
        let arch_conflict = match host.arch {
            "aarch64" => has_x64,
            "x86_64" => has_arm64,
            _ => false,
        };
        if arch_conflict {
            continue;
        }
        if match host.os {
            "macos" => has_mac,
            "windows" => has_win,
            "wsl" => has_wsl,
            _ => has_linux,
        } {
            score += 4;
        }
        if match host.arch {
            "aarch64" => has_arm64,
            "x86_64" => has_x64,
            _ => false,
        } {
            score += 2;
        }
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, idx));
        }
    }
    best.map(|(_, idx)| idx)
}

fn contains_token(haystack: &str, token: &str) -> bool {
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(token) {
        let abs = start + pos;
        let before_ok = abs == 0 || !bytes[abs - 1].is_ascii_alphanumeric();
        let after = abs + token.len();
        let after_ok = after == bytes.len() || !bytes[after].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = abs + token.len();
    }
    false
}

struct ExtractedZipMetadata {
    manifest_value: serde_json::Value,
    manifest: CapabilityPackManifest,
    signing_key_id: Option<String>,
    readme: Option<String>,
}

fn extract_zip_metadata(bytes: &[u8], prefer_zh: bool) -> Result<ExtractedZipMetadata, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|e| format!("Invalid capability ZIP archive: {e}"))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(format!(
            "Capability archive contains too many entries (limit {MAX_ZIP_ENTRIES})"
        ));
    }

    let manifest_raw = {
        let entry = archive
            .by_name("manifest.json")
            .map_err(|_| "Capability archive is missing manifest.json".to_owned())?;
        if entry.size() > MAX_MANIFEST_IN_ZIP_BYTES {
            return Err("manifest.json in capability archive exceeds size limit".to_owned());
        }
        let mut data = String::new();
        entry
            .take(MAX_MANIFEST_IN_ZIP_BYTES + 1)
            .read_to_string(&mut data)
            .map_err(|e| format!("Failed to read manifest.json from archive: {e}"))?;
        if data.len() as u64 > MAX_MANIFEST_IN_ZIP_BYTES {
            return Err("manifest.json in capability archive exceeds size limit".to_owned());
        }
        data
    };
    let manifest_value: serde_json::Value = serde_json::from_str(&manifest_raw)
        .map_err(|e| format!("Invalid manifest.json in archive: {e}"))?;
    let manifest: CapabilityPackManifest = serde_json::from_value(manifest_value.clone())
        .map_err(|e| format!("Invalid capability manifest schema: {e}"))?;
    manifest.validate().map_err(|e| e.to_string())?;

    let signing_key_id = archive
        .by_name("signature.json")
        .ok()
        .filter(|entry| entry.size() <= MAX_SIGNATURE_IN_ZIP_BYTES)
        .and_then(|entry| {
            let mut data = String::new();
            entry
                .take(MAX_SIGNATURE_IN_ZIP_BYTES)
                .read_to_string(&mut data)
                .ok()?;
            serde_json::from_str::<serde_json::Value>(&data)
                .ok()?
                .get("key_id")
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        });

    let readme_candidates = if prefer_zh {
        ["README.zh-CN.md", "README.md", "readme.md"]
    } else {
        ["README.md", "readme.md", "README.zh-CN.md"]
    };
    let mut readme = None;
    for candidate in readme_candidates {
        if let Ok(entry) = archive.by_name(candidate) {
            if entry.size() > MAX_README_BYTES as u64 {
                continue;
            }
            let mut data = String::new();
            if entry
                .take(MAX_README_BYTES as u64)
                .read_to_string(&mut data)
                .is_ok()
                && !data.trim().is_empty()
            {
                readme = Some(data);
                break;
            }
        }
    }

    Ok(ExtractedZipMetadata {
        manifest_value,
        manifest,
        signing_key_id,
        readme,
    })
}
