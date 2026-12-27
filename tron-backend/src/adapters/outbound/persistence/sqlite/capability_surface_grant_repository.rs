//! SQLite adapter for capability surface host permission grants.
//!
//! Uses the shared business database ([`SharedDatabase`]) so the table created
//! by `migrations/nightly.sql` lives beside every other Tron table, WAL and
//! freelist reclaim apply unchanged, and transactions stay consistent.
use super::framework_storage::SharedDatabase;
use crate::application::capability::surface_grants::{
    CapabilitySurfaceGrant, CapabilitySurfaceGrantRepository,
};
use rusqlite::{OptionalExtension, params};

pub struct SqliteCapabilitySurfaceGrantRepository(SharedDatabase);

impl SqliteCapabilitySurfaceGrantRepository {
    pub fn connect(url: &str) -> Result<Self, String> {
        SharedDatabase::open(url)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

fn failure(error: rusqlite::Error) -> String {
    error.to_string()
}

fn read_grant(row: &rusqlite::Row<'_>) -> rusqlite::Result<CapabilitySurfaceGrant> {
    Ok(CapabilitySurfaceGrant {
        pack_id: row.get(0)?,
        permission: row.get(1)?,
        granted: row.get::<_, i64>(2)? != 0,
        updated_at: row.get(3)?,
    })
}

fn list(
    connection: &rusqlite::Connection,
    pack_id: &str,
) -> Result<Vec<CapabilitySurfaceGrant>, String> {
    let mut query = connection
        .prepare(
            "SELECT pack_id, permission, granted, updated_at \
             FROM capability_pack_surface_grants WHERE pack_id=?1 ORDER BY permission",
        )
        .map_err(failure)?;
    query
        .query_map(params![pack_id], read_grant)
        .map_err(failure)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(failure)
}

impl CapabilitySurfaceGrantRepository for SqliteCapabilitySurfaceGrantRepository {
    fn list(&self, pack_id: &str) -> Result<Vec<CapabilitySurfaceGrant>, String> {
        let pack_id = pack_id.to_owned();
        self.0.call_read(
            move |connection| list(connection, &pack_id),
            || "capability surface grant storage is unavailable".into(),
        )
    }

    fn set(&self, grant: &CapabilitySurfaceGrant) -> Result<(), String> {
        let grant = grant.clone();
        self.0.call(
            move |connection| {
                connection
                    .execute(
                        "INSERT INTO capability_pack_surface_grants(pack_id, permission, granted, updated_at) \
                         VALUES (?1, ?2, ?3, ?4) \
                         ON CONFLICT(pack_id, permission) DO UPDATE SET \
                         granted=excluded.granted, updated_at=excluded.updated_at",
                        params![
                            grant.pack_id,
                            grant.permission,
                            i64::from(grant.granted),
                            grant.updated_at
                        ],
                    )
                    .map_err(failure)?;
                Ok::<_, String>(())
            },
            || "capability surface grant storage is unavailable".into(),
        )
    }

    fn remove(&self, pack_id: &str) -> Result<(), String> {
        let pack_id = pack_id.to_owned();
        self.0.call(
            move |connection| {
                let existing = connection
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM capability_pack_surface_grants WHERE pack_id=?1)",
                        params![pack_id],
                        |row| row.get::<_, i64>(0),
                    )
                    .optional()
                    .map_err(failure)?;
                if existing.unwrap_or(0) == 0 {
                    return Ok(());
                }
                connection
                    .execute(
                        "DELETE FROM capability_pack_surface_grants WHERE pack_id=?1",
                        params![pack_id],
                    )
                    .map_err(failure)?;
                Ok::<_, String>(())
            },
            || "capability surface grant storage is unavailable".into(),
        )
    }
}
