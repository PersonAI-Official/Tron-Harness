use super::FrameworkHost;
use crate::application::assistant::NotificationInput;
use crate::application::capability::{
    CAPABILITY_CENTER_INSTALL_INCOMPLETE, CAPABILITY_QUEUE_ERROR_LIMIT,
    CAPABILITY_QUEUE_NAME_LIMIT, CAPABILITY_UNINSTALL_BUNDLED, CAPABILITY_UNINSTALL_BUSY,
    CAPABILITY_UNINSTALL_INCOMPLETE, CAPABILITY_UNINSTALL_REFERENCED, CapabilityEnqueueRecord,
    CapabilityOperationRecord, CapabilityQueueItem, CapabilityQueueOperation,
    CapabilityQueueOutcome, CapabilityQueueStatus,
};

const BUSY_MESSAGES: [&str; 3] = [
    "internal agent is busy",
    "native continuation is busy",
    "external runtime is busy",
];

#[derive(Debug)]
pub enum CapabilityQueueEnqueueError {
    Full,
    Unavailable(String),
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
    },
    WaitingForIdle,
}

fn is_busy_message(error: &str) -> bool {
    BUSY_MESSAGES.contains(&error)
}

impl FrameworkHost {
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

    /// Persist one operation intent. Identical pending operations are returned
    /// as-is, so a double click cannot create duplicate work; a forced uninstall
    /// upgrades a waiting non-forced uninstall.
    pub fn enqueue_capability_operation(
        &self,
        pack_id: &str,
        pack_name: Option<&str>,
        operation: CapabilityQueueOperation,
        force: bool,
        locale: &str,
    ) -> Result<(CapabilityQueueItem, bool), CapabilityQueueEnqueueError> {
        let item = CapabilityQueueItem {
            id: eliteforge_agent_core::SessionRecord::new("").id,
            pack_id: pack_id.to_owned(),
            pack_name: Self::normalize_pack_name(pack_id, pack_name),
            operation,
            force: operation == CapabilityQueueOperation::Uninstall && force,
            release_id: None,
            expected_installed_version: None,
            user_code: None,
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
        user_code: &str,
        locale: &str,
    ) -> Result<(CapabilityQueueItem, bool), CapabilityQueueEnqueueError> {
        let item = CapabilityQueueItem {
            id: eliteforge_agent_core::SessionRecord::new("").id,
            pack_id: pack_id.to_owned(),
            pack_name: Self::normalize_pack_name(pack_id, Some(pack_name)),
            operation: CapabilityQueueOperation::Install,
            force: false,
            release_id: Some(release_id.to_owned()),
            expected_installed_version,
            user_code: Some(user_code.to_owned()),
            locale: locale.to_owned(),
            created_at: chrono::Utc::now().timestamp_millis(),
            status: CapabilityQueueStatus::Queued,
        };
        self.enqueue_queue_item(item)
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
        for entry in entries.flatten() {
            let path = entry.path();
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
    ) -> Result<Option<(Vec<u8>, serde_json::Value)>, String> {
        let (zip_path, manifest_path) = self.staged_download_paths(item_id);
        tokio::task::spawn_blocking(move || {
            if !zip_path.exists() || !manifest_path.exists() {
                return Ok(None);
            }
            let bytes = std::fs::read(&zip_path).map_err(|e| e.to_string())?;
            let manifest_bytes = std::fs::read(&manifest_path).map_err(|e| e.to_string())?;
            let manifest: serde_json::Value =
                serde_json::from_slice(&manifest_bytes).map_err(|e| e.to_string())?;
            Ok(Some((bytes, manifest)))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn write_staged_download(
        &self,
        item_id: &str,
        bytes: &[u8],
        manifest: &serde_json::Value,
    ) -> Result<(), String> {
        let dir = self.capability_downloads_dir();
        let (zip_path, manifest_path) = self.staged_download_paths(item_id);
        let bytes = bytes.to_vec();
        let manifest_bytes = serde_json::to_vec(manifest).map_err(|e| e.to_string())?;
        tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let zip_tmp = zip_path.with_extension("zip.tmp");
            let manifest_tmp = manifest_path.with_extension("json.tmp");
            std::fs::write(&zip_tmp, &bytes).map_err(|e| e.to_string())?;
            std::fs::write(&manifest_tmp, &manifest_bytes).map_err(|e| e.to_string())?;
            std::fs::rename(&manifest_tmp, &manifest_path).map_err(|e| e.to_string())?;
            std::fs::rename(&zip_tmp, &zip_path).map_err(|e| e.to_string())?;
            Ok::<_, String>(())
        })
        .await
        .map_err(|e| e.to_string())?
    }

    async fn prepare_capability_install(
        &self,
        item: &CapabilityQueueItem,
    ) -> Result<PreparedInstall, String> {
        if let Some((bytes, manifest)) = self.read_staged_download(&item.id).await? {
            if self.ensure_external_idle().is_err() {
                return Ok(PreparedInstall::WaitingForIdle);
            }
            return Ok(PreparedInstall::Ready { bytes, manifest });
        }
        let release_id = item
            .release_id
            .as_deref()
            .ok_or_else(|| {
                tron_i18n::t!(
                    "capabilities.center.invalid_request",
                    locale = item.locale.as_str()
                )
                .into_owned()
            })?;
        let user_code = item
            .user_code
            .as_deref()
            .ok_or_else(|| {
                tron_i18n::t!(
                    "capabilities.center.invalid_request",
                    locale = item.locale.as_str()
                )
                .into_owned()
            })?;
        let providers = self.personai_providers().ok_or_else(|| {
            tron_i18n::t!(
                "capabilities.queue.unavailable",
                locale = item.locale.as_str()
            )
            .into_owned()
        })?;
        let detail = providers
            .capability_center_detail(user_code, release_id)
            .await
            .map_err(|e| e.localized_message(&item.locale))?;
        let local = crate::application::capability::center::installed(self, &item.locale)
            .await
            .map_err(|e| e.localized_message(&item.locale))?;
        if let Err(block) = crate::application::capability::center::validate_release(&detail, &local)
        {
            return Err(crate::application::capability::center::install_block_message(
                block,
                &item.locale,
            ));
        }
        if local
            .iter()
            .find(|p| p.id == detail.summary.pack_id)
            .map(|p| &p.version)
            != item.expected_installed_version.as_ref()
        {
            return Err(tron_i18n::t!(
                "capabilities.center.version_changed",
                locale = item.locale.as_str()
            )
            .into_owned());
        }
        let bytes = providers
            .capability_center_download(user_code, &detail)
            .await
            .map_err(|e| e.localized_message(&item.locale))?;
        if self.ensure_external_idle().is_err() {
            self.write_staged_download(&item.id, &bytes, &detail.manifest)
                .await?;
            return Ok(PreparedInstall::WaitingForIdle);
        }
        Ok(PreparedInstall::Ready {
            bytes,
            manifest: detail.manifest,
        })
    }

    async fn execute_capability_install(
        &self,
        item: &CapabilityQueueItem,
    ) -> Result<Option<bool>, String> {
        match self.prepare_capability_install(item).await? {
            PreparedInstall::WaitingForIdle => Ok(None),
            PreparedInstall::Ready { bytes, manifest } => {
                if self.ensure_external_idle().is_err() {
                    self.write_staged_download(&item.id, &bytes, &manifest)
                        .await?;
                    return Ok(None);
                }
                let pack = self
                    .import_center_pack(
                        bytes,
                        manifest,
                        item.expected_installed_version.clone(),
                        &item.locale,
                    )
                    .await?;
                Ok(Some(pack.effective))
            }
        }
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
                        .set_pack_enabled(&item.pack_id, true)
                        .await
                        .map(|()| Some(true)),
                    CapabilityQueueOperation::Disable => self
                        .set_pack_enabled(&item.pack_id, false)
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
            if item.release_id.is_none() || item.user_code.is_none() {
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
        let is_builtin = crate::application::agent::capability_pack_catalog()
            .iter()
            .any(|pack| pack.id == item.pack_id);
        if is_builtin {
            if item.operation == CapabilityQueueOperation::Uninstall {
                return Some(QueueFailure {
                    message: tron_i18n::t!(
                        "capabilities.uninstall_bundled",
                        locale = item.locale.as_str()
                    )
                    .into_owned(),
                    code: Some(CAPABILITY_UNINSTALL_BUNDLED.into()),
                });
            }
            return None;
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
            Ok(Ok(true)) => None,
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
        if error.contains("bundled") {
            (
                tron_i18n::t!("capabilities.uninstall_bundled", locale = locale).into_owned(),
                Some(CAPABILITY_UNINSTALL_BUNDLED.into()),
            )
        } else if error.contains("referenced by a durable run") {
            (
                tron_i18n::t!("capabilities.uninstall_referenced", locale = locale).into_owned(),
                Some(CAPABILITY_UNINSTALL_REFERENCED.into()),
            )
        } else if error.contains("Busy") || error.contains("busy") || error.contains("active") {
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
        let (title, body) = match (item.operation, outcome) {
            (CapabilityQueueOperation::Enable, _) => (
                tron_i18n::t!("capabilities.queue.enabled_title", locale = locale).into_owned(),
                tron_i18n::t!(
                    "capabilities.queue.enabled_body",
                    locale = locale,
                    name = item.pack_name.as_str()
                ),
            ),
            (CapabilityQueueOperation::Disable, _) => (
                tron_i18n::t!("capabilities.queue.disabled_title", locale = locale).into_owned(),
                tron_i18n::t!(
                    "capabilities.queue.disabled_body",
                    locale = locale,
                    name = item.pack_name.as_str()
                ),
            ),
            (CapabilityQueueOperation::Uninstall, _) => (
                tron_i18n::t!("capabilities.queue.uninstalled_title", locale = locale).into_owned(),
                tron_i18n::t!(
                    "capabilities.queue.uninstalled_body",
                    locale = locale,
                    name = item.pack_name.as_str()
                ),
            ),
            (CapabilityQueueOperation::Install, Ok(true)) => (
                tron_i18n::t!("capabilities.queue.installed_title", locale = locale).into_owned(),
                tron_i18n::t!(
                    "capabilities.queue.installed_body",
                    locale = locale,
                    name = item.pack_name.as_str()
                ),
            ),
            (CapabilityQueueOperation::Install, Ok(false)) => (
                tron_i18n::t!("capabilities.queue.installed_title", locale = locale).into_owned(),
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
        };
        // A removed or uninstalled package has no detail page to open.
        let href = if item.operation == CapabilityQueueOperation::Uninstall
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
