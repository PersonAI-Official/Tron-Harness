use std::{
    env,
    error::Error,
    fmt, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use chrono::Utc;
use rand::random;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

const CONTROL_DATABASE_ENV: &str = "TRON_BACKEND_CONTROL_DATABASE_URL";
pub use crate::shared::time::DEFAULT_TIME_ZONE as DEFAULT_PROFILE_TIME_ZONE;

#[derive(Clone)]
pub struct ProfileRegistryService {
    connection: Arc<Mutex<Connection>>,
    bound_id: String,
    reload: Arc<tokio::sync::Notify>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileRecord {
    pub profile_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub active: bool,
}

pub type CurrentProfileContext = ProfileRecord;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapProfileStatus {
    pub time_zone: String,
    pub active_profile: ProfileRecord,
}

#[derive(Debug)]
pub enum ProfileRegistryError {
    Storage(rusqlite::Error),
    LockPoisoned,
    ProfileNotFound(String),
    InvalidInput(&'static str),
}

impl fmt::Display for ProfileRegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Storage(error) => write!(formatter, "profile registry storage failed: {error}"),
            Self::LockPoisoned => formatter.write_str("profile registry lock is poisoned"),
            Self::ProfileNotFound(profile_id) => {
                write!(formatter, "profile `{profile_id}` was not found")
            }
            Self::InvalidInput(field) => write!(formatter, "{field} is required"),
        }
    }
}

impl Error for ProfileRegistryError {}

impl From<rusqlite::Error> for ProfileRegistryError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Storage(error)
    }
}

impl ProfileRegistryService {
    pub fn from_environment() -> Result<Self, ProfileRegistryError> {
        let database_url = env::var(CONTROL_DATABASE_ENV)
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(default_control_database_url);
        Self::new(database_url)
    }

    pub fn new(database_url: impl AsRef<str>) -> Result<Self, ProfileRegistryError> {
        let database_url = database_url.as_ref();
        if database_url != ":memory:" && !database_url.starts_with("file:")
            && let Some(parent) = Path::new(database_url).parent() {
                fs::create_dir_all(parent).map_err(|_| {
                    ProfileRegistryError::Storage(rusqlite::Error::InvalidPath(
                        parent.to_path_buf(),
                    ))
                })?;
            }
        let connection = Connection::open(database_url)?;
        connection.execute_batch("PRAGMA foreign_keys = ON;")?;
        crate::adapters::outbound::persistence::sqlite::schema::initialize_profiles(&connection)?;

        let tx = connection.unchecked_transaction()?;
        let bound_id = Self::ensure_active(&tx)?;
        tx.commit()?;
        Ok(Self {
            connection: Arc::new(Mutex::new(connection)),
            bound_id,
            reload: Default::default(),
        })
    }

    pub async fn wait_for_switch(&self) {
        self.reload.notified().await
    }

    fn ensure_active(db: &Connection) -> Result<String, ProfileRegistryError> {
        let first=db.query_row("SELECT profile_id FROM local_profiles ORDER BY active DESC,last_used DESC,profile_id LIMIT 1",[],|r|r.get::<_,String>(0)).optional()?;
        let id = match first {
            Some(id) => id,
            None => Self::insert(db, "Tron", None)?,
        };
        db.execute(
            "UPDATE local_profiles SET active=1 WHERE profile_id=?1 AND active=0",
            [&id],
        )?;
        Ok(id)
    }

    fn insert(
        db: &Connection,
        name: &str,
        avatar: Option<&str>,
    ) -> Result<String, ProfileRegistryError> {
        let id = format!("profile-{:032x}", random::<u128>());
        db.execute(
            "INSERT INTO local_profiles(profile_id,display_name,avatar_url) VALUES(?1,?2,?3)",
            params![id, name, avatar],
        )?;
        Ok(id)
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Connection>, ProfileRegistryError> {
        self.connection
            .lock()
            .map_err(|_| ProfileRegistryError::LockPoisoned)
    }

    pub fn list(&self) -> Result<Vec<ProfileRecord>, ProfileRegistryError> {
        let db = self.lock()?;
        let mut query=db.prepare("SELECT profile_id,display_name,avatar_url,active FROM local_profiles ORDER BY active DESC,last_used DESC,profile_id")?;
        let rows = query.query_map([], |r| {
            Ok(ProfileRecord {
                profile_id: r.get(0)?,
                display_name: r.get(1)?,
                avatar_url: r.get(2)?,
                active: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn active(&self) -> Result<Option<ProfileRecord>, ProfileRegistryError> {
        Ok(self
            .list()?
            .into_iter()
            .find(|p| p.active && p.profile_id == self.bound_id))
    }

    pub fn current_context(&self) -> Result<CurrentProfileContext, ProfileRegistryError> {
        self.active()?
            .ok_or_else(|| ProfileRegistryError::ProfileNotFound(self.bound_id.clone()))
    }

    pub fn bootstrap_status(&self) -> Result<BootstrapProfileStatus, ProfileRegistryError> {
        let active_profile = self.current_context()?;
        Ok(BootstrapProfileStatus {
            time_zone: self.time_zone(&active_profile.profile_id)?,
            active_profile,
        })
    }

    pub fn time_zone(&self, id: &str) -> Result<String, ProfileRegistryError> {
        Ok(self.lock()?.query_row(
            "SELECT time_zone FROM local_profiles WHERE profile_id=?1",
            [id],
            |r| r.get(0),
        )?)
    }

    pub fn active_time_zone(&self) -> String {
        self.time_zone(&self.bound_id)
            .ok()
            .and_then(|zone| crate::shared::time::parse_time_zone(&zone).map(|tz| tz.name().to_owned()))
            .unwrap_or_else(|| DEFAULT_PROFILE_TIME_ZONE.to_owned())
    }

    pub fn set_time_zone(&self, id: &str, zone: &str) -> Result<String, ProfileRegistryError> {
        let tz = crate::shared::time::parse_time_zone(zone)
            .ok_or(ProfileRegistryError::InvalidInput("timeZone"))?;
        let canonical = tz.name();
        self.lock()?.execute(
            "UPDATE local_profiles SET time_zone=?2 WHERE profile_id=?1",
            params![id, canonical],
        )?;
        Ok(canonical.into())
    }

    pub fn save(
        &self,
        id: Option<&str>,
        name: &str,
        avatar: Option<&str>,
    ) -> Result<String, ProfileRegistryError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 {
            return Err(ProfileRegistryError::InvalidInput("displayName"));
        }
        if let Some(url) = avatar
            && (url.len() > 262144
                || ![
                    "data:image/png;base64,",
                    "data:image/jpeg;base64,",
                    "data:image/webp;base64,",
                ]
                .iter()
                .any(|prefix| url.starts_with(prefix)))
            {
                return Err(ProfileRegistryError::InvalidInput("avatarUrl"));
            }
        let db = self.lock()?;
        let Some(id) = id else {
            return Self::insert(&db, name, avatar);
        };
        if db.execute(
            "UPDATE local_profiles SET display_name=?2,avatar_url=?3 WHERE profile_id=?1",
            params![id, name, avatar],
        )? == 0
        {
            return Err(ProfileRegistryError::ProfileNotFound(id.into()));
        }
        Ok(id.into())
    }

    pub fn change(&self, id: &str, remove: bool) -> Result<String, ProfileRegistryError> {
        let mut db = self.lock()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let count = if remove {
            tx.execute("DELETE FROM local_profiles WHERE profile_id=?1", [id])?
        } else {
            tx.execute("UPDATE local_profiles SET active=0 WHERE active=1", [])?;
            tx.execute(
                "UPDATE local_profiles SET active=1,last_used=?2 WHERE profile_id=?1",
                params![id, Utc::now().timestamp_millis()],
            )?
        };
        if count == 0 {
            return Err(ProfileRegistryError::ProfileNotFound(id.into()));
        }
        let next = Self::ensure_active(&tx)?;
        tx.commit()?;
        if next != self.bound_id {
            self.reload.notify_one();
        }
        Ok(next)
    }
}

fn default_control_database_url() -> String {
    let home = env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home)
        .join(".tron/control/profiles.sqlite")
        .display()
        .to_string()
}
