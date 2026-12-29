//! Durable queue for capability package operations.
//!
//! The queue only holds intent. Execution stays in the Framework host so the
//! same idle gate and rollback used by direct requests apply to queued work.
//! Storage is expressed as a repository port; SQLite is one implementation.

use std::sync::{Arc, Mutex};

/// Upper bound for waiting operations. The UI never needs a deeper backlog and
/// the bound keeps one profile from growing an unbounded work list.
pub const CAPABILITY_QUEUE_LIMIT: usize = 100;
/// Completed operations retained for display and diagnostics.
pub const CAPABILITY_OPERATION_LOG_LIMIT: usize = 30;
/// Display name copied from the enqueue request; diagnostics only.
pub const CAPABILITY_QUEUE_NAME_LIMIT: usize = 120;
/// Raw runtime error retained in the log entry.
pub const CAPABILITY_QUEUE_ERROR_LIMIT: usize = 500;

/// Application error codes shared with the direct uninstall endpoint. These are
/// persisted with a failed uninstall so the UI can offer the force flow after an
/// immediate attempt, and remain visible in the operation log.
pub const CAPABILITY_UNINSTALL_REFERENCED: &str = "101031002";
pub const CAPABILITY_UNINSTALL_INCOMPLETE: &str = "101031003";
pub const CAPABILITY_UNINSTALL_BUSY: &str = "101031004";
pub const CAPABILITY_CENTER_INSTALL_INCOMPLETE: &str = "101038003";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapabilityQueueOperation {
    Enable,
    Disable,
    Uninstall,
    Install,
}

impl CapabilityQueueOperation {
    pub fn storage_value(self) -> &'static str {
        match self {
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Uninstall => "uninstall",
            Self::Install => "install",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "enable" => Some(Self::Enable),
            "disable" => Some(Self::Disable),
            "uninstall" => Some(Self::Uninstall),
            "install" => Some(Self::Install),
            _ => None,
        }
    }
}

/// Execution state shown by the capability center. `Running` is in-memory only:
/// a restart reloads every pending row as `Queued` and retries it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CapabilityQueueStatus {
    #[default]
    Queued,
    Running,
}

#[derive(Debug, Clone)]
pub struct CapabilityQueueItem {
    /// Order key from the process-wide identity generator (never a database sequence).
    pub sequence: i64,
    pub id: String,
    pub pack_id: String,
    pub pack_name: String,
    pub operation: CapabilityQueueOperation,
    /// Explicit force confirmation; only meaningful for uninstall.
    pub force: bool,
    /// Capability center release ID; only meaningful for install.
    pub release_id: Option<String>,
    /// Optimistic installed version check; only meaningful for install.
    pub expected_installed_version: Option<String>,
    /// Pinned archive SHA-256 reviewed by the user; only meaningful for install.
    pub expected_sha256: Option<String>,
    pub locale: String,
    pub created_at: i64,
    pub status: CapabilityQueueStatus,
}

#[derive(Debug, Clone)]
pub struct CapabilityOperationRecord {
    pub item_id: String,
    pub pack_id: String,
    pub pack_name: String,
    pub operation: CapabilityQueueOperation,
    pub force: bool,
    pub succeeded: bool,
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub finished_at: i64,
}

#[derive(Debug, Clone)]
pub enum CapabilityQueueOutcome {
    Pending,
    Succeeded,
    Failed { error: String, code: Option<String> },
}

#[derive(Debug, Clone)]
pub enum CapabilityEnqueueRecord {
    Queued {
        item: CapabilityQueueItem,
        was_empty: bool,
    },
    Existing(CapabilityQueueItem),
    Full,
}

/// One item in a dependency-ordered batch submission.
#[derive(Debug, Clone)]
pub struct CapabilityBatchEnqueueItem {
    pub item: CapabilityQueueItem,
    /// Whether this item depends on an earlier item in the same batch.
    pub has_in_batch_dependency: bool,
}

#[derive(Debug, Clone)]
pub enum CapabilityBatchEnqueueRecord {
    Queued(Vec<(CapabilityQueueItem, bool)>),
    Full,
    Conflict(String),
}

/// Storage port. Every mutation that must stay consistent is one call so the
/// adapter can keep it inside a single SQLite transaction.
pub trait CapabilityQueueRepository: Send {
    /// Pending items in submission order.
    fn items(&mut self) -> Result<Vec<CapabilityQueueItem>, String>;
    /// Completed operations, newest first, bounded by the retention limit.
    fn log(&mut self) -> Result<Vec<CapabilityOperationRecord>, String>;
    fn has_items(&mut self) -> Result<bool, String>;
    /// Atomically de-duplicate `(pack_id, operation)`, enforce the queue limit
    /// and append the item. A stronger uninstall request upgrades a waiting
    /// non-forced uninstall in place. The returned `was_empty` reports the queue
    /// state before insertion so the caller can attempt an immediate drain.
    fn enqueue(&mut self, item: CapabilityQueueItem) -> Result<CapabilityEnqueueRecord, String>;
    /// Atomically enqueue a dependency-ordered install batch in one transaction.
    fn enqueue_batch(
        &mut self,
        items: Vec<CapabilityBatchEnqueueItem>,
        running_item_id: Option<&str>,
    ) -> Result<CapabilityBatchEnqueueRecord, String>;
    /// Atomically remove the item, append its result and trim the log.
    fn complete(&mut self, item_id: &str, record: &CapabilityOperationRecord)
    -> Result<(), String>;
    fn outcome(&mut self, item_id: &str) -> Result<CapabilityQueueOutcome, String>;
}

/// Serializes access to one repository, following the platform service shape
/// used by capability resources and PersonAI storage.
#[derive(Clone)]
pub struct CapabilityQueueService(Arc<Mutex<Box<dyn CapabilityQueueRepository>>>);

impl CapabilityQueueService {
    pub fn new(repository: impl CapabilityQueueRepository + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(repository))))
    }

    fn repo(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, Box<dyn CapabilityQueueRepository>>, String> {
        self.0
            .lock()
            .map_err(|_| "capability queue storage is unavailable".to_string())
    }

    pub fn items(&self) -> Result<Vec<CapabilityQueueItem>, String> {
        self.repo()?.items()
    }

    pub fn log(&self) -> Result<Vec<CapabilityOperationRecord>, String> {
        self.repo()?.log()
    }

    pub fn has_items(&self) -> Result<bool, String> {
        self.repo()?.has_items()
    }

    pub fn enqueue(&self, item: CapabilityQueueItem) -> Result<CapabilityEnqueueRecord, String> {
        self.repo()?.enqueue(item)
    }

    pub fn enqueue_batch(
        &self,
        items: Vec<CapabilityBatchEnqueueItem>,
        running_item_id: Option<&str>,
    ) -> Result<CapabilityBatchEnqueueRecord, String> {
        self.repo()?.enqueue_batch(items, running_item_id)
    }

    pub fn complete(
        &self,
        item_id: &str,
        record: &CapabilityOperationRecord,
    ) -> Result<(), String> {
        self.repo()?.complete(item_id, record)
    }

    pub fn outcome(&self, item_id: &str) -> Result<CapabilityQueueOutcome, String> {
        self.repo()?.outcome(item_id)
    }
}
