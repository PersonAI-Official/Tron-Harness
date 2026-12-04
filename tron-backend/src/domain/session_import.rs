use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImportSourceKind {
    #[serde(rename = "opencode")]
    OpenCode,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "dsh")]
    Dsh,
}

impl ImportSourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::Codex => "codex",
            Self::Dsh => "dsh",
        }
    }

    pub fn from_str_value(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "opencode" => Some(Self::OpenCode),
            "codex" => Some(Self::Codex),
            "dsh" => Some(Self::Dsh),
            _ => None,
        }
    }

    pub fn system_agent_code(self) -> &'static str {
        match self {
            Self::OpenCode => "opencode",
            Self::Codex => "codex",
            Self::Dsh => "dsh",
        }
    }

    pub fn runtime_adapter_code(self) -> &'static str {
        match self {
            Self::OpenCode => "OPENCODE_RUN",
            Self::Codex => "CODEX_EXEC",
            Self::Dsh => "DSH_HEADLESS",
        }
    }

    pub fn all() -> [Self; 3] {
        [Self::OpenCode, Self::Codex, Self::Dsh]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OnboardingStatus {
    Pending,
    Completed,
    Dismissed,
    AutoSkipped,
}

impl OnboardingStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Completed => "COMPLETED",
            Self::Dismissed => "DISMISSED",
            Self::AutoSkipped => "AUTO_SKIPPED",
        }
    }

    pub fn from_db(value: &str) -> Option<Self> {
        match value {
            "PENDING" => Some(Self::Pending),
            "COMPLETED" => Some(Self::Completed),
            "DISMISSED" => Some(Self::Dismissed),
            "AUTO_SKIPPED" => Some(Self::AutoSkipped),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OnboardingAction {
    Dismiss,
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum WorkspaceMappingMode {
    Create,
    Existing,
    QuickChat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DuplicatePolicy {
    #[default]
    Skip,
    Overwrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ImportJobStatus {
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ImportItemStatus {
    Succeeded,
    Skipped,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionImportError {
    InvalidRequest,
    EmptySelection,
    JobNotFound,
    WorkspaceNotFound,
    SpaceNotFound,
    WorkspacePathUnavailable,
    WorkspaceNameRequired,
    MappingMissing,
    SourceUnavailable(String),
    SessionNotFound(String),
    AlreadyImported,
    Cancelled,
    StorageFailure(String),
}

impl std::fmt::Display for SessionImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidRequest => write!(f, "invalid session import request"),
            Self::EmptySelection => write!(f, "empty session selection"),
            Self::JobNotFound => write!(f, "session import job not found"),
            Self::WorkspaceNotFound => write!(f, "target directory not found"),
            Self::SpaceNotFound => write!(f, "active workspace scope not found"),
            Self::WorkspacePathUnavailable => write!(f, "workspace directory is unavailable"),
            Self::WorkspaceNameRequired => write!(f, "workspace name is required"),
            Self::MappingMissing => write!(f, "workspace mapping is missing"),
            Self::SourceUnavailable(msg) => write!(f, "source unavailable: {msg}"),
            Self::SessionNotFound(msg) => write!(f, "external session not found: {msg}"),
            Self::AlreadyImported => write!(f, "external session already imported"),
            Self::Cancelled => write!(f, "import job cancelled"),
            Self::StorageFailure(msg) => write!(f, "storage failure: {msg}"),
        }
    }
}

impl std::error::Error for SessionImportError {}
