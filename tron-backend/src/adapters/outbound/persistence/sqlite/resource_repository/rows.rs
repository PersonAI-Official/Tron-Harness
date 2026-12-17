use rusqlite::Error as SqliteError;

use crate::{
    domain::resource::{
        ResourceError, ResourceFileRecord, ResourceKind, ResourceProducerKind, ResourceProvenance,
    },
    shared::time::timestamp_from_millis,
};

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_string())
        .filter(|text| !text.is_empty())
}

/// The `name` field of a stored agent config: absent or `null` yields `None`,
/// any other scalar yields its text form.
fn config_name(json: Option<&str>) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(json?).ok()?;
    match value.get("name")? {
        serde_json::Value::Null => None,
        name => Some(
            name.as_str()
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| name.to_string()),
        ),
    }
}

pub(super) fn file_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ResourceFileRecord> {
    let kind_text: String = row.get(2)?;
    let category: String = row.get(13)?;
    let producer_kind_text: String = row.get(14)?;
    let user_code = non_empty(row.get(15)?);
    let agent_code = non_empty(row.get(16)?);
    let project_code = non_empty(row.get(17)?);
    let directory_code = non_empty(row.get(18)?);
    let project_name = non_empty(row.get(19)?);
    let directory_name = non_empty(row.get(20)?);
    // The third COALESCE branch: the `name` field of the platform agent config
    // is read in Rust instead of a JSON SQL function.
    let stored_agent_name: Option<String> = row.get(21)?;
    let agent_name = if stored_agent_name.is_some() {
        non_empty(stored_agent_name)
    } else {
        non_empty(config_name(row.get::<_, Option<String>>(22)?.as_deref()))
    };
    let producer_kind = ResourceProducerKind::parse(&producer_kind_text).or_else(|| {
        if agent_code.is_some() {
            Some(ResourceProducerKind::Agent)
        } else {
            Some(ResourceProducerKind::Manual)
        }
    });
    Ok(ResourceFileRecord {
        workspace_code: row.get(0)?,
        resource_code: row.get(1)?,
        kind: ResourceKind::parse(&kind_text)
            .ok_or(ResourceError::StorageFailure)
            .map_err(resource_to_sqlite_error)?,
        name: row.get(3)?,
        description: row.get(4)?,
        category,
        provenance: ResourceProvenance {
            producer_kind,
            user_code,
            agent_code,
            agent_name,
            project_code,
            project_name,
            directory_code,
            directory_name,
        },
        file_name: row.get(5)?,
        file_extension: row.get(6)?,
        byte_size: row.get::<_, i64>(7)? as u64,
        storage_locator: row.get(8)?,
        allow_inheritance: row.get::<_, i64>(9)? != 0,
        revision: row.get::<_, i64>(10)? as u64,
        created_at: timestamp_from_millis(row.get(11)?),
        updated_at: timestamp_from_millis(row.get(12)?),
    })
}

pub(super) fn bool_to_int(value: bool) -> i64 {
    i64::from(value)
}

fn resource_to_sqlite_error(_error: ResourceError) -> SqliteError {
    SqliteError::InvalidQuery
}
