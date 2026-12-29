use super::FrameworkHost;
use crate::application::assistant::NotificationInput;
use crate::application::capability::center::CapabilityInstallRequest;
use crate::application::capability::{
    CAPABILITY_CENTER_INSTALL_INCOMPLETE, CAPABILITY_QUEUE_ERROR_LIMIT,
    CAPABILITY_QUEUE_NAME_LIMIT, CAPABILITY_UNINSTALL_BUSY, CAPABILITY_UNINSTALL_INCOMPLETE,
    CAPABILITY_UNINSTALL_REFERENCED, CapabilityBatchEnqueueItem, CapabilityBatchEnqueueRecord,
    CapabilityEnqueueRecord, CapabilityOperationRecord, CapabilityQueueItem,
    CapabilityQueueOperation, CapabilityQueueOutcome, CapabilityQueueStatus,
};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub(super) const LOCAL_IMPORT_RELEASE_ID: &str = "local:import";
// Keep newly written staged archives and temp files safe from a concurrent
// prune pass between `write_staged_download` and `enqueue_queue_item`.
const STAGED_FILE_PRUNE_GRACE: std::time::Duration = std::time::Duration::from_secs(60);

const BUSY_MESSAGES: [&str; 3] = [
    "internal agent is busy",
    "native continuation is busy",
    "external runtime is busy",
];

#[derive(Debug)]
pub enum CapabilityQueueEnqueueError {
    Full,
    Conflict(String),
    Unavailable(String),
}

#[derive(Debug)]
pub enum LocalImportEnqueueError {
    Rejected(String),
    Full,
    Unavailable(String),
}

#[derive(Debug, Clone)]
pub struct LocalImportEnqueued {
    pub item: CapabilityQueueItem,
    pub was_empty: bool,
    pub version: String,
}

#[derive(Debug, Clone)]
pub struct CapabilityQueueSnapshot {
    pub agent_busy: bool,
    pub items: Vec<CapabilityQueueItem>,
    pub log: Vec<CapabilityOperationRecord>,
}

struct QueueFailure {
    message: String,
    code: Option<String>,
}

/// Process-local dependency graph of queued install items, so the runner
/// only skips items that directly or transitively depend on a failed item.
///
/// Unrelated packs in the same batch continue installing normally.
#[derive(Default)]
struct InstallBatchLedger {
    /// Dependency item id → direct dependent item ids.
    dependents: HashMap<String, Vec<String>>,
    /// Dependent item id → direct dependency item ids.
    dependencies: HashMap<String, Vec<String>>,
    /// Blocked item id → name of the root pack whose install failed.
    failed_reason: HashMap<String, String>,
}

fn install_batch_ledger() -> &'static Mutex<InstallBatchLedger> {
    static LEDGER: OnceLock<Mutex<InstallBatchLedger>> = OnceLock::new();
    LEDGER.get_or_init(|| Mutex::new(InstallBatchLedger::default()))
}

impl InstallBatchLedger {
    fn register_edges(&mut self, edges: &[(String, String)]) {
        for (dep_id, consumer_id) in edges {
            if dep_id == consumer_id {
                continue;
            }
            let deps = self.dependents.entry(dep_id.clone()).or_default();
            if !deps.contains(consumer_id) {
                deps.push(consumer_id.clone());
            }
            let revs = self.dependencies.entry(consumer_id.clone()).or_default();
            if !revs.contains(dep_id) {
                revs.push(dep_id.clone());
            }
        }
    }

    fn forget(&mut self, item_id: &str) {
        if let Some(children) = self.dependents.remove(item_id) {
            for child in children {
                if let Some(revs) = self.dependencies.get_mut(&child) {
                    revs.retain(|id| id != item_id);
                    if revs.is_empty() {
                        self.dependencies.remove(&child);
                    }
                }
            }
        }
        if let Some(parents) = self.dependencies.remove(item_id) {
            for parent in parents {
                if let Some(children) = self.dependents.get_mut(&parent) {
                    children.retain(|id| id != item_id);
                    if children.is_empty() {
                        self.dependents.remove(&parent);
                    }
                }
            }
        }
        self.failed_reason.remove(item_id);
    }

    /// Marks every direct and transitive dependent of `item_id` as blocked by
    /// `pack_name` and returns those item ids.
    fn fail(&mut self, item_id: &str, pack_name: &str) -> Vec<String> {
        let mut blocked = Vec::new();
        let mut stack = self.dependents.get(item_id).cloned().unwrap_or_default();
        while let Some(next_id) = stack.pop() {
            if self.failed_reason.contains_key(&next_id) {
                continue;
            }
            self.failed_reason
                .insert(next_id.clone(), pack_name.to_owned());
            blocked.push(next_id.clone());
            if let Some(children) = self.dependents.get(&next_id) {
                stack.extend(children.iter().cloned());
            }
        }
        blocked
    }

    /// Name of the failed dependency blocking `item_id`, if any.
    fn failed_predecessor(&self, item_id: &str) -> Option<String> {
        self.failed_reason.get(item_id).cloned()
    }
}

fn lock_install_batches() -> std::sync::MutexGuard<'static, InstallBatchLedger> {
    install_batch_ledger()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn dependency_failed_message(locale: &str, failed_pack_name: &str) -> String {
    tron_i18n::t!(
        "capabilities.queue.dependency_failed",
        locale = locale,
        name = failed_pack_name
    )
}

fn dependency_referenced_message(locale: &str, dependent_names: &[String]) -> String {
    tron_i18n::t!(
        "capabilities.uninstall_dependency_referenced",
        locale = locale,
        names = dependent_names.join(", ")
    )
}

/// Clears the in-memory "running" marker on every exit path, including the
/// transient-busy return that leaves the item queued.
struct RunningGuard<'a>(&'a std::sync::Mutex<Option<String>>);

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut running) = self.0.lock() {
            *running = None;
        }
    }
}

enum PreparedInstall {
    Ready {
        bytes: Vec<u8>,
        manifest: serde_json::Value,
        expected_signing_key_id: Option<String>,
    },
    WaitingForIdle,
    /// The target release is already on disk, typically because a previous
    /// attempt was interrupted after the package files were committed.
    AlreadyInstalled,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StagedDownloadMetadata {
    manifest: serde_json::Value,
    #[serde(default)]
    expected_signing_key_id: Option<String>,
}

pub(super) fn is_busy_message(error: &str) -> bool {
    BUSY_MESSAGES.contains(&error)
}

impl FrameworkHost {
    pub(crate) fn bind_capability_registry(
        &self,
        registry: crate::application::capability::GitHubCapabilityRegistry,
    ) -> Result<(), String> {
        self.0
            .capability_registry
            .set(registry)
            .map_err(|_| "capability registry is already bound".to_string())
    }

    fn capability_registry(
        &self,
    ) -> Result<&crate::application::capability::GitHubCapabilityRegistry, String> {
        self.0
            .capability_registry
            .get()
            .ok_or_else(|| "capability registry is unavailable".to_string())
    }

    pub(crate) fn bind_capability_queue(
        &self,
        service: crate::application::capability::CapabilityQueueService,
    ) -> Result<(), String> {
        self.0
            .capability_queue
            .set(service)
            .map_err(|_| "capability queue is already bound".to_string())
    }

    fn capability_queue(
        &self,
    ) -> Result<&crate::application::capability::CapabilityQueueService, String> {
        self.0
            .capability_queue
            .get()
            .ok_or_else(|| "capability queue is unavailable".to_string())
    }

    pub fn external_idle(&self) -> bool {
        self.ensure_external_idle().is_ok()
    }

    pub fn has_pending_capability_operations(&self) -> Result<bool, String> {
        self.capability_queue()?.has_items()
    }

    pub async fn wait_capability_queue_wakeup(&self) {
        self.0.capability_queue_notify.notified().await;
    }

    fn normalize_pack_name(pack_id: &str, pack_name: Option<&str>) -> String {
        pack_name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(|name| {
                name.chars()
                    .take(CAPABILITY_QUEUE_NAME_LIMIT)
                    .collect::<String>()
            })
            .unwrap_or_else(|| pack_id.to_owned())
    }

    fn enqueue_queue_item(
        &self,
        item: CapabilityQueueItem,
    ) -> Result<(CapabilityQueueItem, bool), CapabilityQueueEnqueueError> {
        let service = self
            .capability_queue()
            .map_err(CapabilityQueueEnqueueError::Unavailable)?;
        match service
            .enqueue(item)
            .map_err(CapabilityQueueEnqueueError::Unavailable)?
        {
            CapabilityEnqueueRecord::Queued { item, was_empty } => {
                self.0.capability_queue_notify.notify_one();
                Ok((item, was_empty))
            }
            CapabilityEnqueueRecord::Existing(item) => {
                self.0.capability_queue_notify.notify_one();
                Ok((item, false))
            }
            CapabilityEnqueueRecord::Full => Err(CapabilityQueueEnqueueError::Full),
        }
    }

    fn next_sequence(&self) -> Result<i64, CapabilityQueueEnqueueError> {
        self.0
            .id_provider
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .next_id()
            .map(|id| id.value())
            .map_err(|error| CapabilityQueueEnqueueError::Unavailable(error.to_string()))
    }

    /// Persist one operation intent. Identical pending operations are returned
    /// as-is, so a double click cannot create duplicate work; a forced uninstall
    /// or disable upgrades a waiting non-forced one.
    pub fn enqueue_capability_operation(
        &self,
        pack_id: &str,
        pack_name: Option<&str>,
        operation: CapabilityQueueOperation,
        force: bool,
        locale: &str,
    ) -> Result<(CapabilityQueueItem, bool), CapabilityQueueEnqueueError> {
        let item = CapabilityQueueItem {
            sequence: self.next_sequence()?,
            id: eliteforge_agent_core::SessionRecord::new("").id,
            pack_id: pack_id.to_owned(),
            pack_name: Self::normalize_pack_name(pack_id, pack_name),
            operation,
            force: matches!(
                operation,
                CapabilityQueueOperation::Uninstall | CapabilityQueueOperation::Disable
            ) && force,
            release_id: None,
            expected_installed_version: None,
            expected_sha256: None,
            locale: locale.to_owned(),
            created_at: chrono::Utc::now().timestamp_millis(),
            status: CapabilityQueueStatus::Queued,
        };
        self.enqueue_queue_item(item)
    }

    /// Persist an asynchronous capability center install/update request and wake
    /// the background queue runner immediately.
    pub fn enqueue_capability_install(
        &self,
        pack_id: &str,
        pack_name: &str,
        release_id: &str,
        expected_installed_version: Option<String>,
        expected_sha256: &str,
        locale: &str,
    ) -> Result<(CapabilityQueueItem, bool), CapabilityQueueEnqueueError> {
        let item = self.install_queue_item(
            pack_id,
            pack_name,
            release_id,
            expected_installed_version,
            expected_sha256,
            locale,
        )?;
        self.enqueue_queue_item(item)
    }

    /// Atomically enqueue one dependency-aware install batch in the given
    /// topological order and register exact dependency edges so a failed
    /// package only blocks its direct and transitive dependents.
    pub fn enqueue_capability_install_batch(
        &self,
        requests: &[CapabilityInstallRequest<'_>],
        locale: &str,
    ) -> Result<Vec<(CapabilityQueueItem, bool)>, CapabilityQueueEnqueueError> {
        let service = self
            .capability_queue()
            .map_err(CapabilityQueueEnqueueError::Unavailable)?;
        let mut items = Vec::with_capacity(requests.len());
        for request in requests {
            items.push(CapabilityBatchEnqueueItem {
                item: self.install_queue_item(
                    request.pack_id,
                    request.pack_name,
                    request.release_id,
                    request.expected_installed_version.clone(),
                    request.expected_sha256,
                    locale,
                )?,
                has_in_batch_dependency: !request.depends_on.is_empty(),
            });
        }
        // Hold the ledger mutex across SQLite commit + edge registration so the
        // background runner can never observe a failed dependency before its
        // dependent edges are registered. Lock order is always ledger -> repo.
        let mut ledger = lock_install_batches();
        let running_item_id = self
            .0
            .capability_queue_running
            .lock()
            .ok()
            .and_then(|running| running.clone());
        let enqueued = match service
            .enqueue_batch(items, running_item_id.as_deref())
            .map_err(CapabilityQueueEnqueueError::Unavailable)?
        {
            CapabilityBatchEnqueueRecord::Queued(enqueued) => enqueued,
            CapabilityBatchEnqueueRecord::Full => return Err(CapabilityQueueEnqueueError::Full),
            CapabilityBatchEnqueueRecord::Conflict(message) => {
                return Err(CapabilityQueueEnqueueError::Conflict(message));
            }
        };
        let pack_to_item: HashMap<&str, &str> = enqueued
            .iter()
            .map(|(item, _)| (item.pack_id.as_str(), item.id.as_str()))
            .collect();
        let mut edges = Vec::new();
        for request in requests {
            if let Some(consumer_id) = pack_to_item.get(request.pack_id) {
                for dep_pack_id in &request.depends_on {
                    if let Some(dep_id) = pack_to_item.get(dep_pack_id) {
                        edges.push(((*dep_id).to_owned(), (*consumer_id).to_owned()));
                    }
                }
            }
        }
        if !edges.is_empty() {
            ledger.register_edges(&edges);
        }
        drop(ledger);
        self.0.capability_queue_notify.notify_one();
        Ok(enqueued)
    }

    /// Validate and stage a local capability ZIP archive, then append it to
    /// the persistent execution queue. The staged file is written before the
    /// SQLite row is inserted so the runner never wakes up to a missing file.
    pub async fn enqueue_local_import(
        &self,
        bytes: Vec<u8>,
        locale: &str,
    ) -> Result<LocalImportEnqueued, LocalImportEnqueueError> {
        let host = self.clone();
        let (bytes, package_id, package_name, version, manifest, expected_sha256) =
            tokio::task::spawn_blocking(move || {
                use sha2::{Digest, Sha256};
                let (package_id, package_name, version, manifest) = host
                    .inspect_import_archive(&bytes, None, None)
                    .map_err(LocalImportEnqueueError::Rejected)?;
                let expected_sha256 = hex::encode(Sha256::digest(&bytes));
                Ok::<_, LocalImportEnqueueError>((
                    bytes,
                    package_id,
                    package_name,
                    version,
                    manifest,
                    expected_sha256,
                ))
            })
            .await
            .map_err(|e| LocalImportEnqueueError::Unavailable(e.to_string()))??;
        let sequence = self.next_sequence().map_err(|err| match err {
            CapabilityQueueEnqueueError::Full => LocalImportEnqueueError::Full,
            CapabilityQueueEnqueueError::Conflict(msg) => LocalImportEnqueueError::Rejected(msg),
            CapabilityQueueEnqueueError::Unavailable(msg) => {
                LocalImportEnqueueError::Unavailable(msg)
            }
        })?;
        let item_id = eliteforge_agent_core::SessionRecord::new("").id;
        if let Err(err) = self
            .write_staged_download(&item_id, &bytes, &manifest, None)
            .await
        {
            self.remove_staged_download(&item_id);
            return Err(LocalImportEnqueueError::Unavailable(err));
        }
        let item = CapabilityQueueItem {
            sequence,
            id: item_id.clone(),
            pack_id: package_id.clone(),
            pack_name: Self::normalize_pack_name(&package_id, Some(&package_name)),
            operation: CapabilityQueueOperation::Install,
            force: false,
            release_id: Some(LOCAL_IMPORT_RELEASE_ID.to_owned()),
            expected_installed_version: None,
            expected_sha256: Some(expected_sha256.clone()),
            locale: locale.to_owned(),
            created_at: chrono::Utc::now().timestamp_millis(),
            status: CapabilityQueueStatus::Queued,
        };
        match self.enqueue_queue_item(item) {
            Ok((existing, was_empty)) => {
                if existing.id != item_id {
                    self.remove_staged_download(&item_id);
                    if existing.release_id.as_deref() != Some(LOCAL_IMPORT_RELEASE_ID)
                        || existing.expected_sha256.as_deref() != Some(expected_sha256.as_str())
                    {
                        return Err(LocalImportEnqueueError::Rejected(tron_i18n::t!(
                            "capabilities.queue.install_already_queued",
                            locale = locale,
                            name = existing.pack_name.as_str()
                        )));
                    }
                    return Ok(LocalImportEnqueued {
                        item: existing,
                        was_empty: false,
                        version,
                    });
                }
                Ok(LocalImportEnqueued {
                    item: existing,
                    was_empty,
                    version,
                })
            }
            Err(CapabilityQueueEnqueueError::Full) => {
                self.remove_staged_download(&item_id);
                Err(LocalImportEnqueueError::Full)
            }
            Err(CapabilityQueueEnqueueError::Conflict(err)) => {
                self.remove_staged_download(&item_id);
                Err(LocalImportEnqueueError::Rejected(err))
            }
            Err(CapabilityQueueEnqueueError::Unavailable(err)) => {
                self.remove_staged_download(&item_id);
                Err(LocalImportEnqueueError::Unavailable(err))
            }
        }
    }

    fn install_queue_item(
        &self,
        pack_id: &str,
        pack_name: &str,
        release_id: &str,
        expected_installed_version: Option<String>,
        expected_sha256: &str,
        locale: &str,
    ) -> Result<CapabilityQueueItem, CapabilityQueueEnqueueError> {
        Ok(CapabilityQueueItem {
            sequence: self.next_sequence()?,
            id: eliteforge_agent_core::SessionRecord::new("").id,
            pack_id: pack_id.to_owned(),
            pack_name: Self::normalize_pack_name(pack_id, Some(pack_name)),
            operation: CapabilityQueueOperation::Install,
            force: false,
            release_id: Some(release_id.to_owned()),
            expected_installed_version,
            expected_sha256: Some(expected_sha256.to_ascii_lowercase()),
            locale: locale.to_owned(),
            created_at: chrono::Utc::now().timestamp_millis(),
            status: CapabilityQueueStatus::Queued,
        })
    }

    fn capability_downloads_dir(&self) -> std::path::PathBuf {
        self.0.path.with_extension("capability-downloads")
    }

    fn staged_download_paths(&self, item_id: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = self.capability_downloads_dir();
        (
            dir.join(format!("{item_id}.zip")),
            dir.join(format!("{item_id}.manifest.json")),
        )
    }

    fn remove_staged_download(&self, item_id: &str) {
        let (zip_path, manifest_path) = self.staged_download_paths(item_id);
        for path in [
            zip_path.clone(),
            manifest_path.clone(),
            zip_path.with_extension("zip.tmp"),
            manifest_path.with_extension("json.tmp"),
        ] {
            let _ = std::fs::remove_file(path);
        }
    }

    fn prune_staged_downloads(&self, pending: &[CapabilityQueueItem]) {
        let dir = self.capability_downloads_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return;
        };
        let keep = pending
            .iter()
            .filter(|item| item.operation == CapabilityQueueOperation::Install)
            .map(|item| item.id.as_str())
            .collect::<std::collections::HashSet<_>>();
        let now = std::time::SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            let is_recent = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .ok()
                .is_some_and(|modified| {
                    now.duration_since(modified)
                        .map_or(true, |age| age < STAGED_FILE_PRUNE_GRACE)
                });
            if is_recent {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let item_id = name
                .strip_suffix(".zip")
                .or_else(|| name.strip_suffix(".manifest.json"))
                .or_else(|| name.strip_suffix(".zip.tmp"))
                .or_else(|| name.strip_suffix(".manifest.json.tmp"));
            if item_id.is_none_or(|id| !keep.contains(id)) {
                let _ = std::fs::remove_file(path);
            }
        }
    }

    async fn read_staged_download(
        &self,
        item_id: &str,
        expected_sha256: &str,
    ) -> Result<Option<(Vec<u8>, serde_json::Value, Option<String>)>, String> {
        let (zip_path, manifest_path) = self.staged_download_paths(item_id);
        let expected_sha = expected_sha256.to_ascii_lowercase();
        tokio::task::spawn_blocking(move || {
            use sha2::{Digest, Sha256};
            if !zip_path.exists() || !manifest_path.exists() {
                return Ok(None);
            }
            let bytes = std::fs::read(&zip_path).map_err(|e| e.to_string())?;
            let actual_sha = hex::encode(Sha256::digest(&bytes));
            if actual_sha != expected_sha {
                let _ = std::fs::remove_file(&zip_path);
                let _ = std::fs::remove_file(&manifest_path);
                return Ok(None);
            }
            let manifest_bytes = std::fs::read(&manifest_path).map_err(|e| e.to_string())?;
            let metadata: StagedDownloadMetadata =
                serde_json::from_slice(&manifest_bytes).map_err(|e| e.to_string())?;
            Ok(Some((
                bytes,
                metadata.manifest,
                metadata.expected_signing_key_id,
            )))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn write_staged_download(
        &self,
        item_id: &str,
        bytes: &[u8],
        manifest: &serde_json::Value,
        expected_signing_key_id: Option<&str>,
    ) -> Result<(), String> {
        let dir = self.capability_downloads_dir();
        let (zip_path, manifest_path) = self.staged_download_paths(item_id);
        let bytes = bytes.to_vec();
        let metadata = StagedDownloadMetadata {
            manifest: manifest.clone(),
            expected_signing_key_id: expected_signing_key_id.map(str::to_owned),
        };
        let manifest_bytes = serde_json::to_vec(&metadata).map_err(|e| e.to_string())?;
        tokio::task::spawn_blocking(move || {
            use std::io::Write;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let mut manifest_tmp =
                tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
            manifest_tmp
                .write_all(&manifest_bytes)
                .map_err(|e| e.to_string())?;
            manifest_tmp
                .persist(&manifest_path)
                .map_err(|e| e.error.to_string())?;

            let mut zip_tmp = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
            zip_tmp.write_all(&bytes).map_err(|e| e.to_string())?;
            zip_tmp
                .persist(&zip_path)
                .map_err(|e| e.error.to_string())?;
            Ok::<_, String>(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn prepare_capability_install(
        &self,
        item: &CapabilityQueueItem,
    ) -> Result<PreparedInstall, String> {
        let expected_sha256 = item
            .expected_sha256
            .as_deref()
            .filter(|sha| crate::application::capability::github_registry::is_hex_sha256(sha))
            .ok_or_else(|| {
                tron_i18n::t!(
                    "capabilities.center.invalid_request",
                    locale = item.locale.as_str()
                )
                .into_owned()
            })?;
        if let Some((bytes, manifest, expected_signing_key_id)) =
            self.read_staged_download(&item.id, expected_sha256).await?
        {
            if self.ensure_external_idle().is_err() {
                return Ok(PreparedInstall::WaitingForIdle);
            }
            return Ok(PreparedInstall::Ready {
                bytes,
                manifest,
                expected_signing_key_id,
            });
        }
        let release_id = item.release_id.as_deref().ok_or_else(|| {
            tron_i18n::t!(
                "capabilities.center.invalid_request",
                locale = item.locale.as_str()
            )
            .into_owned()
        })?;
        let registry = self.capability_registry().map_err(|_| {
            tron_i18n::t!(
                "capabilities.queue.unavailable",
                locale = item.locale.as_str()
            )
            .into_owned()
        })?;
        let detail = registry
            .resolve_release_for_install(release_id, &item.locale, expected_sha256)
            .await
            .map_err(|e| match e {
                crate::application::capability::error::CapabilityCenterError::IntegrityMismatch(
                    _,
                ) => tron_i18n::t!(
                    "capabilities.center.release_changed",
                    locale = item.locale.as_str()
                )
                .into_owned(),
                other => other.localized_message(&item.locale),
            })?;
        if detail
            .expected_sha256
            .as_deref()
            .is_none_or(|sha| !sha.eq_ignore_ascii_case(expected_sha256))
        {
            return Err(tron_i18n::t!(
                "capabilities.center.release_changed",
                locale = item.locale.as_str()
            )
            .into_owned());
        }
        let local = crate::application::capability::center::installed(self, &item.locale)
            .await
            .map_err(|e| e.localized_message(&item.locale))?;
        let local_version = local
            .iter()
            .find(|p| p.id == detail.pack_id)
            .map(|p| p.version.clone());
        if local_version.as_deref() == Some(detail.version.as_str()) {
            // The target release is already installed. This is the state left
            // behind when an earlier attempt (or the app itself) was stopped
            // after the package was committed. Resume the install bookkeeping
            // instead of reporting the release as not newer.
            return Ok(PreparedInstall::AlreadyInstalled);
        }
        // Dependencies are resolved transitively; the queue installs them in
        // front of this item within the same batch.
        if let Err(block) =
            crate::application::capability::center::validate_release(&detail, registry, &local)
                .await
        {
            return Err(
                crate::application::capability::center::install_block_message(block, &item.locale),
            );
        }
        if local_version.as_deref() != item.expected_installed_version.as_deref() {
            return Err(tron_i18n::t!(
                "capabilities.center.version_changed",
                locale = item.locale.as_str()
            )
            .into_owned());
        }
        let bytes = registry
            .download_release(&detail)
            .await
            .map_err(|e| e.localized_message(&item.locale))?;
        {
            use sha2::{Digest, Sha256};
            let actual_sha = hex::encode(Sha256::digest(&bytes));
            if !actual_sha.eq_ignore_ascii_case(expected_sha256) {
                return Err(tron_i18n::t!(
                    "capabilities.center.release_changed",
                    locale = item.locale.as_str()
                )
                .into_owned());
            }
        }
        if self.ensure_external_idle().is_err() {
            self.write_staged_download(
                &item.id,
                &bytes,
                &detail.manifest_value,
                detail.signing_key_id.as_deref(),
            )
            .await?;
            return Ok(PreparedInstall::WaitingForIdle);
        }
        Ok(PreparedInstall::Ready {
            bytes,
            manifest: detail.manifest_value,
            expected_signing_key_id: detail.signing_key_id,
        })
    }

    async fn execute_capability_install(
        &self,
        item: &CapabilityQueueItem,
    ) -> Result<Option<bool>, String> {
        if Self::builtin_pack(&item.pack_id) {
            return Err("built-in and system capability packs do not need installation".into());
        }
        if item.release_id.as_deref() == Some(LOCAL_IMPORT_RELEASE_ID) {
            let expected_sha256 = item
                .expected_sha256
                .as_deref()
                .filter(|sha| crate::application::capability::github_registry::is_hex_sha256(sha))
                .ok_or_else(|| {
                    tron_i18n::t!(
                        "capabilities.center.invalid_request",
                        locale = item.locale.as_str()
                    )
                    .into_owned()
                })?;
            let Some((bytes, _manifest, _expected_signing_key_id)) =
                self.read_staged_download(&item.id, expected_sha256).await?
            else {
                return Err(tron_i18n::t!(
                    "capabilities.center.local_import_missing",
                    locale = item.locale.as_str()
                )
                .into_owned());
            };
            if self.ensure_external_idle().is_err() {
                return Ok(None);
            }
            let pack = self
                .import_pack_checked(bytes, None, None, item.locale.clone())
                .await?;
            return Ok(Some(pack.effective));
        }
        match self.prepare_capability_install(item).await? {
            PreparedInstall::WaitingForIdle => Ok(None),
            PreparedInstall::AlreadyInstalled => {
                Ok(Some(self.finish_interrupted_install(item).await?))
            }
            PreparedInstall::Ready {
                bytes,
                manifest,
                expected_signing_key_id,
            } => {
                if self.ensure_external_idle().is_err() {
                    self.write_staged_download(
                        &item.id,
                        &bytes,
                        &manifest,
                        expected_signing_key_id.as_deref(),
                    )
                    .await?;
                    return Ok(None);
                }
                let pack = self
                    .import_center_pack(
                        bytes,
                        manifest,
                        item.expected_installed_version.clone(),
                        expected_signing_key_id,
                        &item.locale,
                    )
                    .await?;
                Ok(Some(pack.effective))
            }
        }
    }

    /// Finish bookkeeping for an install whose target release is already on
    /// disk. The package files were committed before the interruption, so the
    /// remaining work is clearing the failure notice and making sure the pack
    /// is enabled again.
    async fn finish_interrupted_install(&self, item: &CapabilityQueueItem) -> Result<bool, String> {
        self.clear_pack_failure(&item.pack_id);
        if self.is_pack_active(&item.pack_id) {
            return Ok(true);
        }
        self.set_pack_enabled(&item.pack_id, true, &item.locale)
            .await?;
        Ok(self.is_pack_active(&item.pack_id))
    }

    /// Execute waiting operations in order until the queue is empty, the remote
    /// idle gate closes, or `limit` operations have completed. A real failure is
    /// recorded and removed; later items still run.
    pub async fn process_capability_queue(&self, limit: usize) -> Result<(), String> {
        let _serial = self.0.capability_queue_lock.lock().await;
        let Some(service) = self.0.capability_queue.get() else {
            return Ok(());
        };
        for _ in 0..limit {
            let pending = service.items()?;
            self.prune_staged_downloads(&pending);
            let Some(item) = pending.into_iter().next() else {
                return Ok(());
            };
            // An earlier item of the same install batch failed while this one
            // was still being submitted: fail it without running.
            if item.operation == CapabilityQueueOperation::Install
                && let Some(predecessor) = lock_install_batches().failed_predecessor(&item.id)
            {
                self.complete_skipped_install(&item, service, &predecessor)?;
                continue;
            }
            // Reconfiguring while a run is active is rejected by the operations
            // below. Install can still download and stage while Agents are busy,
            // then wait for idle before importing into the runtime.
            if item.operation != CapabilityQueueOperation::Install
                && self.ensure_external_idle().is_err()
            {
                return Ok(());
            }
            if let Some(failure) = self.capability_queue_preflight(&item).await {
                if item.operation == CapabilityQueueOperation::Install {
                    self.remove_staged_download(&item.id);
                    self.record_pack_failure(&item.pack_id, failure.message.clone(), false);
                }
                let record = self.capability_queue_record(
                    &item,
                    false,
                    Some(failure.message.clone()),
                    failure.code,
                );
                service.complete(&item.id, &record)?;
                tracing::warn!(
                    pack = %item.pack_id,
                    operation = item.operation.storage_value(),
                    error = %failure.message,
                    "queued capability operation skipped"
                );
                if item.operation == CapabilityQueueOperation::Install {
                    self.fail_install_batch(&item, service)?;
                }
                continue;
            }
            let outcome: Result<Option<bool>, String> = {
                if let Ok(mut running) = self.0.capability_queue_running.lock() {
                    *running = Some(item.id.clone());
                }
                let _guard = RunningGuard(&self.0.capability_queue_running);
                match item.operation {
                    CapabilityQueueOperation::Uninstall => self
                        .uninstall_pack(&item.pack_id, item.force)
                        .await
                        .map(|()| Some(false)),
                    CapabilityQueueOperation::Enable => self
                        .set_pack_enabled(&item.pack_id, true, &item.locale)
                        .await
                        .map(|()| Some(true)),
                    CapabilityQueueOperation::Disable => self
                        .set_pack_enabled(&item.pack_id, false, &item.locale)
                        .await
                        .map(|()| Some(false)),
                    CapabilityQueueOperation::Install => {
                        self.execute_capability_install(&item).await
                    }
                }
            };
            match outcome {
                Ok(None) => {
                    // Download completed and staged while Agents are busy; keep
                    // queued and retry when the idle gate opens.
                    return Ok(());
                }
                Ok(Some(enabled)) => {
                    if item.operation == CapabilityQueueOperation::Install {
                        self.remove_staged_download(&item.id);
                        lock_install_batches().forget(&item.id);
                    }
                    let record = self.capability_queue_record(&item, true, None, None);
                    service.complete(&item.id, &record)?;
                    self.notify_capability_queue_result(&item, Ok(enabled));
                    tracing::info!(
                        pack = %item.pack_id,
                        operation = item.operation.storage_value(),
                        "queued capability operation completed"
                    );
                }
                Err(error) if is_busy_message(&error) => {
                    // Another run started between the idle check and execution.
                    // Keep the head item queued and retry on the next pass.
                    return Ok(());
                }
                Err(error) => {
                    if item.operation == CapabilityQueueOperation::Install {
                        self.remove_staged_download(&item.id);
                        self.record_pack_failure(&item.pack_id, error.clone(), false);
                    }
                    let (message, code) = self.capability_queue_failure(&item, &error);
                    let record =
                        self.capability_queue_record(&item, false, Some(message.clone()), code);
                    service.complete(&item.id, &record)?;
                    if item.operation == CapabilityQueueOperation::Install {
                        self.notify_capability_queue_result(&item, Err(&message));
                        self.fail_install_batch(&item, service)?;
                    }
                    tracing::warn!(
                        pack = %item.pack_id,
                        operation = item.operation.storage_value(),
                        error = %message,
                        "queued capability operation failed"
                    );
                }
            }
        }
        Ok(())
    }

    /// Complete `item` as failed because `failed_pack_name`'s install in the
    /// same batch failed first; the item never runs.
    fn complete_skipped_install(
        &self,
        item: &CapabilityQueueItem,
        service: &crate::application::capability::CapabilityQueueService,
        failed_pack_name: &str,
    ) -> Result<(), String> {
        let message = dependency_failed_message(&item.locale, failed_pack_name);
        self.remove_staged_download(&item.id);
        self.record_pack_failure(&item.pack_id, message.clone(), false);
        let record = self.capability_queue_record(
            item,
            false,
            Some(message.clone()),
            Some(CAPABILITY_CENTER_INSTALL_INCOMPLETE.into()),
        );
        service.complete(&item.id, &record)?;
        self.notify_capability_queue_result(item, Err(&message));
        lock_install_batches().forget(&item.id);
        tracing::warn!(
            pack = %item.pack_id,
            failed_pack = failed_pack_name,
            "queued capability install skipped after a failed dependency"
        );
        Ok(())
    }

    /// Fail every still-queued item that shares the failed item's install batch.
    /// Items submitted after this point are caught by the head check in
    /// [`Self::process_capability_queue`].
    fn fail_install_batch(
        &self,
        item: &CapabilityQueueItem,
        service: &crate::application::capability::CapabilityQueueService,
    ) -> Result<(), String> {
        let siblings = {
            let mut ledger = lock_install_batches();
            let siblings = ledger.fail(&item.id, &item.pack_name);
            ledger.forget(&item.id);
            siblings
        };
        if siblings.is_empty() {
            return Ok(());
        }
        let pending = service.items()?;
        for sibling in pending
            .into_iter()
            .filter(|sibling| siblings.contains(&sibling.id))
        {
            self.complete_skipped_install(&sibling, service, &item.pack_name)?;
        }
        Ok(())
    }

    pub fn capability_queue_snapshot(&self) -> Result<CapabilityQueueSnapshot, String> {
        let service = self.capability_queue()?;
        let agent_busy = !self.external_idle();
        let mut items = service.items()?;
        if let Some(running) = self
            .0
            .capability_queue_running
            .lock()
            .ok()
            .and_then(|running| running.clone())
        {
            for item in &mut items {
                if item.id == running {
                    item.status = CapabilityQueueStatus::Running;
                }
            }
        }
        Ok(CapabilityQueueSnapshot {
            agent_busy,
            items,
            log: service.log()?,
        })
    }

    pub fn capability_queue_outcome(
        &self,
        item_id: &str,
    ) -> Result<CapabilityQueueOutcome, String> {
        self.capability_queue()?.outcome(item_id)
    }

    /// `None` means the operation can still run. A failure is written to the
    /// operation log and the next queued item continues.
    async fn capability_queue_preflight(&self, item: &CapabilityQueueItem) -> Option<QueueFailure> {
        if item.operation == CapabilityQueueOperation::Install {
            if Self::builtin_pack(&item.pack_id) {
                return Some(QueueFailure {
                    message: tron_i18n::t!(
                        "capabilities.center.builtin",
                        locale = item.locale.as_str()
                    )
                    .into_owned(),
                    code: Some(CAPABILITY_CENTER_INSTALL_INCOMPLETE.into()),
                });
            }
            if item.release_id.is_none()
                || item.expected_sha256.as_deref().is_none_or(|sha| {
                    !crate::application::capability::github_registry::is_hex_sha256(sha)
                })
            {
                return Some(QueueFailure {
                    message: tron_i18n::t!(
                        "capabilities.center.invalid_request",
                        locale = item.locale.as_str()
                    )
                    .into_owned(),
                    code: Some(CAPABILITY_CENTER_INSTALL_INCOMPLETE.into()),
                });
            }
            return None;
        }
        if item.operation == CapabilityQueueOperation::Disable
            && !self.pack_can_disable(&item.pack_id)
        {
            return Some(QueueFailure {
                message: "system capability packs cannot be disabled".into(),
                code: None,
            });
        }
        if item.operation == CapabilityQueueOperation::Uninstall
            && !self.pack_can_uninstall(&item.pack_id)
        {
            return Some(QueueFailure {
                message: "built-in and system capability packs cannot be uninstalled".into(),
                code: Some(CAPABILITY_UNINSTALL_INCOMPLETE.to_string()),
            });
        }
        if Self::builtin_pack(&item.pack_id) {
            if !self.is_pack_installed(&item.pack_id) {
                return Some(QueueFailure {
                    message: tron_i18n::t!(
                        "capabilities.queue.pack_missing",
                        locale = item.locale.as_str(),
                        name = item.pack_name.as_str()
                    ),
                    code: (item.operation == CapabilityQueueOperation::Uninstall)
                        .then(|| CAPABILITY_UNINSTALL_INCOMPLETE.to_string()),
                });
            }
            return self.enabled_dependent_failure(item).await;
        }
        let root = self.0.pack_root.clone();
        let pack_id = item.pack_id.clone();
        let locale = item.locale.clone();
        let installed = tokio::task::spawn_blocking(move || {
            crate::application::agent::query_installed_capability_packs(
                &root,
                &locale,
                false,
                Some(&pack_id),
            )
            .map(|packs| !packs.is_empty())
        })
        .await;
        let failure_code = (item.operation == CapabilityQueueOperation::Uninstall)
            .then(|| CAPABILITY_UNINSTALL_INCOMPLETE.to_string());
        match installed {
            Ok(Ok(true)) => self.enabled_dependent_failure(item).await,
            Ok(Ok(false)) => Some(QueueFailure {
                message: tron_i18n::t!(
                    "capabilities.queue.pack_missing",
                    locale = item.locale.as_str(),
                    name = item.pack_name.as_str()
                ),
                code: failure_code,
            }),
            Ok(Err(error)) => Some(QueueFailure {
                message: error,
                code: failure_code,
            }),
            Err(error) => Some(QueueFailure {
                message: error.to_string(),
                code: failure_code,
            }),
        }
    }

    /// Removing or disabling a pack that enabled installed packs still depend
    /// on needs an explicit force; the failure keeps the referenced code so the
    /// UI can offer it.
    async fn enabled_dependent_failure(&self, item: &CapabilityQueueItem) -> Option<QueueFailure> {
        if item.force
            || !matches!(
                item.operation,
                CapabilityQueueOperation::Uninstall | CapabilityQueueOperation::Disable
            )
        {
            return None;
        }
        let dependents = match crate::application::capability::center::enabled_dependents_of(
            self,
            &item.locale,
            &item.pack_id,
        )
        .await
        {
            Ok(dependents) => dependents,
            Err(error) => {
                // Without the manifest catalog the check cannot decide; let the
                // runtime's own reference checks run instead of blocking.
                tracing::warn!(
                    %error,
                    pack = %item.pack_id,
                    "installed pack catalog unavailable; skipping dependent check"
                );
                return None;
            }
        };
        if dependents.is_empty() {
            return None;
        }
        Some(QueueFailure {
            message: dependency_referenced_message(
                &item.locale,
                &dependents
                    .iter()
                    .map(|(_, name)| name.clone())
                    .collect::<Vec<_>>(),
            ),
            code: Some(CAPABILITY_UNINSTALL_REFERENCED.into()),
        })
    }

    /// Maps a runtime failure to the log's localized message and stable code.
    /// Uninstall failures keep the direct endpoint's codes so the UI can offer
    /// the existing force confirmation after an immediate attempt.
    fn capability_queue_failure(
        &self,
        item: &CapabilityQueueItem,
        error: &str,
    ) -> (String, Option<String>) {
        if item.operation == CapabilityQueueOperation::Install {
            return (
                format!(
                    "{}: {error}",
                    tron_i18n::t!(
                        "capabilities.center.install_incomplete",
                        locale = item.locale.as_str()
                    )
                ),
                Some(CAPABILITY_CENTER_INSTALL_INCOMPLETE.into()),
            );
        }
        if item.operation != CapabilityQueueOperation::Uninstall {
            return (error.to_owned(), None);
        }
        let locale = item.locale.as_str();
        if error.contains("Busy") || error.contains("busy") || error.contains("active") {
            (
                tron_i18n::t!("capabilities.uninstall_busy", locale = locale).into_owned(),
                Some(CAPABILITY_UNINSTALL_BUSY.into()),
            )
        } else {
            (
                format!(
                    "{}: {error}",
                    tron_i18n::t!("capabilities.uninstall_incomplete", locale = locale)
                ),
                Some(CAPABILITY_UNINSTALL_INCOMPLETE.into()),
            )
        }
    }

    fn capability_queue_record(
        &self,
        item: &CapabilityQueueItem,
        succeeded: bool,
        error: Option<String>,
        error_code: Option<String>,
    ) -> CapabilityOperationRecord {
        CapabilityOperationRecord {
            item_id: item.id.clone(),
            pack_id: item.pack_id.clone(),
            pack_name: item.pack_name.clone(),
            operation: item.operation,
            force: item.force,
            succeeded,
            error: error.map(|error| error.chars().take(CAPABILITY_QUEUE_ERROR_LIMIT).collect()),
            error_code,
            finished_at: chrono::Utc::now().timestamp_millis(),
        }
    }

    fn notify_capability_queue_result(
        &self,
        item: &CapabilityQueueItem,
        outcome: Result<bool, &str>,
    ) {
        let Some(assistants) = self.assistants() else {
            return;
        };
        let locale = item.locale.as_str();
        // Only a completed enable makes skills active: an Install whose pack
        // remains disabled (`Ok(false)`, e.g. a local import or an upgrade of
        // a disabled pack) must keep the original notice.
        let enabled_in_effect = matches!(
            (item.operation, outcome),
            (CapabilityQueueOperation::Enable, Ok(true))
                | (CapabilityQueueOperation::Install, Ok(true))
        );
        let unassigned_skills = if enabled_in_effect {
            match self.unassigned_pack_skills() {
                Ok(mut groups) => groups.remove(&item.pack_id).unwrap_or_default(),
                Err(error) => {
                    tracing::warn!(
                        %error,
                        pack = %item.pack_id,
                        "unassigned pack skill lookup failed"
                    );
                    Vec::new()
                }
            }
        } else {
            Vec::new()
        };
        let has_unassigned_skills = !unassigned_skills.is_empty();
        let (title, body) = if has_unassigned_skills {
            let skills = unassigned_skill_notice(&unassigned_skills);
            (
                tron_i18n::t!(
                    "capabilities.queue.unassigned_skills_title",
                    locale = locale
                )
                .into_owned(),
                tron_i18n::t!(
                    "capabilities.queue.unassigned_skills_body",
                    locale = locale,
                    name = item.pack_name.as_str(),
                    skills = skills.as_str()
                ),
            )
        } else {
            match (item.operation, outcome) {
                (CapabilityQueueOperation::Enable, _) => (
                    tron_i18n::t!("capabilities.queue.enabled_title", locale = locale).into_owned(),
                    tron_i18n::t!(
                        "capabilities.queue.enabled_body",
                        locale = locale,
                        name = item.pack_name.as_str()
                    ),
                ),
                (CapabilityQueueOperation::Disable, _) => (
                    tron_i18n::t!("capabilities.queue.disabled_title", locale = locale)
                        .into_owned(),
                    tron_i18n::t!(
                        "capabilities.queue.disabled_body",
                        locale = locale,
                        name = item.pack_name.as_str()
                    ),
                ),
                (CapabilityQueueOperation::Uninstall, _) => (
                    tron_i18n::t!("capabilities.queue.uninstalled_title", locale = locale)
                        .into_owned(),
                    tron_i18n::t!(
                        "capabilities.queue.uninstalled_body",
                        locale = locale,
                        name = item.pack_name.as_str()
                    ),
                ),
                (CapabilityQueueOperation::Install, Ok(true)) => (
                    tron_i18n::t!("capabilities.queue.installed_title", locale = locale)
                        .into_owned(),
                    tron_i18n::t!(
                        "capabilities.queue.installed_body",
                        locale = locale,
                        name = item.pack_name.as_str()
                    ),
                ),
                (CapabilityQueueOperation::Install, Ok(false))
                    if item.release_id.as_deref() == Some(LOCAL_IMPORT_RELEASE_ID) =>
                {
                    (
                        tron_i18n::t!("capabilities.queue.imported_title", locale = locale)
                            .into_owned(),
                        tron_i18n::t!(
                            "capabilities.queue.imported_body",
                            locale = locale,
                            name = item.pack_name.as_str()
                        ),
                    )
                }
                (CapabilityQueueOperation::Install, Ok(false)) => (
                    tron_i18n::t!("capabilities.queue.installed_title", locale = locale)
                        .into_owned(),
                    tron_i18n::t!(
                        "capabilities.queue.installed_disabled_body",
                        locale = locale,
                        name = item.pack_name.as_str()
                    ),
                ),
                (CapabilityQueueOperation::Install, Err(error)) => (
                    tron_i18n::t!("capabilities.queue.install_failed_title", locale = locale)
                        .into_owned(),
                    tron_i18n::t!(
                        "capabilities.queue.install_failed_body",
                        locale = locale,
                        name = item.pack_name.as_str(),
                        error = error
                    ),
                ),
            }
        };
        // A removed or uninstalled package has no detail page to open.
        let href = if has_unassigned_skills {
            format!("/settings/capability-packs/{}?assignSkills=1", item.pack_id)
        } else if item.operation == CapabilityQueueOperation::Uninstall
            || (item.operation == CapabilityQueueOperation::Install && outcome.is_err())
        {
            "/settings/capability-packs".to_string()
        } else {
            format!("/settings/capability-packs/{}", item.pack_id)
        };
        let input = NotificationInput {
            // Replaying an item after a crash must not create a second notice.
            dedup_key: format!("capability-queue:{}", item.id),
            assistant_code: None,
            title,
            body,
            category: "Capability".into(),
            target: serde_json::json!({
                "href": href,
                "packId": item.pack_id,
            }),
        };
        if let Err(error) = assistants.notify(input) {
            tracing::warn!(%error, pack = %item.pack_id, "capability queue notification failed");
        }
    }
}

/// At most this many skill names are listed in one queue notice; longer packs
/// are summarized with a trailing ellipsis instead of an unbounded message.
const UNASSIGNED_SKILL_NOTICE_LIMIT: usize = 5;
/// Hard character budget for the joined skill-name fragment.
const UNASSIGNED_SKILL_NOTICE_MAX_CHARS: usize = 180;

fn unassigned_skill_notice(names: &[String]) -> String {
    let mut text = String::new();
    for (index, name) in names.iter().take(UNASSIGNED_SKILL_NOTICE_LIMIT).enumerate() {
        if index > 0 {
            text.push_str(", ");
        }
        text.push_str(name);
        if text.chars().count() >= UNASSIGNED_SKILL_NOTICE_MAX_CHARS {
            text = text
                .chars()
                .take(UNASSIGNED_SKILL_NOTICE_MAX_CHARS)
                .collect();
            text.push('…');
            return text;
        }
    }
    if names.len() > UNASSIGNED_SKILL_NOTICE_LIMIT {
        text.push_str(", …");
    }
    text
}
