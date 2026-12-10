use std::{error::Error, fmt};

#[derive(Clone)]
pub struct AppReadiness {
    probe: Option<AppReadinessProbe>,
    startup_status: AppReadinessStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppReadinessStatus {
    pub storage_ready: bool,
    pub graph_ready: bool,
    pub rag_ready: bool,
}

#[derive(Clone)]
struct AppReadinessProbe {
    database_url: String,
    graph_storage_path: String,
}

impl AppReadiness {
    pub fn new(database_url: impl Into<String>, graph_storage_path: impl Into<String>) -> Self {
        Self {
            probe: Some(AppReadinessProbe {
                database_url: database_url.into(),
                graph_storage_path: graph_storage_path.into(),
            }),
            startup_status: AppReadinessStatus {
                storage_ready: false,
                graph_ready: false,
                rag_ready: false,
            },
        }
    }

    pub fn validated_ready() -> Self {
        Self {
            probe: None,
            startup_status: AppReadinessStatus {
                storage_ready: true,
                graph_ready: true,
                rag_ready: true,
            },
        }
    }

    pub fn check(&self) -> AppReadinessStatus {
        let Some(probe) = &self.probe else {
            return self.startup_status;
        };

        let storage_ready = crate::adapters::outbound::persistence::sqlite::framework_storage::SharedDatabase::open(&probe.database_url).is_ok();
        AppReadinessStatus {
            storage_ready,
            graph_ready: true,
            rag_ready: true,
        }
    }
}

#[derive(Debug)]
pub enum AppBootstrapError {
    DatabaseInitFailed {
        source: std::io::Error,
    },
    ProfileRegistryInitFailed {
        source: crate::application::profile::ProfileRegistryError,
    },
}

impl fmt::Display for AppBootstrapError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DatabaseInitFailed { .. } => {
                formatter.write_str("temporary database failed to initialize")
            }
            Self::ProfileRegistryInitFailed { .. } => {
                formatter.write_str("profile registry failed to initialize")
            }
        }
    }
}

impl Error for AppBootstrapError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::DatabaseInitFailed { source } => Some(source),
            Self::ProfileRegistryInitFailed { source } => Some(source),
        }
    }
}

pub(super) fn cleanup_legacy_graph_storage(graph_storage_path: &str) {
    let trimmed = graph_storage_path.trim();
    if trimmed.is_empty() || trimmed == ":memory:" {
        return;
    }
    let main_path = std::path::PathBuf::from(trimmed);
    let mut wal_os = main_path.as_os_str().to_os_string();
    wal_os.push(".wal");
    let wal_path = std::path::PathBuf::from(wal_os);
    for path in [main_path, wal_path] {
        if !path.exists() {
            continue;
        }
        let result = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        if let Err(error) = result {
            tracing::warn!(path = %path.display(), %error, "failed to remove legacy graph storage");
        }
    }
}
