use std::collections::BTreeSet;

use rusqlite::{Connection, params};

use crate::{
    adapters::outbound::persistence::sqlite::in_lists::InList,
    application::agent::framework_runtime::is_builtin_capability_pack,
    application::skill::{PackSkillAssignmentSummary, SkillRegistryRepository},
    domain::skill::{
        AgentSkillAssignment, RegistrySkill, SkillError, SkillManagedBy, SkillSourceType,
        SkillUpdateStatus,
    },
    shared::time::{
        option_timestamp_from_millis, option_timestamp_to_millis, timestamp_from_millis,
        timestamp_to_millis,
    },
};

struct SqliteSkillRegistryRepositorySql<'a> {
    connection: &'a mut Connection,
}
pub struct SqliteSkillRegistryRepository {
    connection: crate::adapters::outbound::persistence::sqlite::framework_storage::SharedDatabase,
}

impl<'a> SqliteSkillRegistryRepositorySql<'a> {
    pub fn initialize(
        _database_url: &str,
        connection: &'a mut Connection,
    ) -> Result<Self, SkillError> {
        crate::adapters::outbound::persistence::sqlite::schema::initialize_business(connection)
            .map_err(storage_error)?;
        Ok(Self { connection })
    }
}

impl SqliteSkillRegistryRepositorySql<'_> {
    fn list_registry_skills(&mut self) -> Result<Vec<RegistrySkill>, SkillError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT skill_name, source_ref, source_type, registry_path, declared_version, compatibility,
                        update_status, managed_by, last_checked_at, last_updated_at, last_error,
                        created_at, updated_at, provider_pack_id, available
                 FROM registry_skills
                 ORDER BY skill_name ASC",
            )
            .map_err(storage_error)?;
        statement
            .query_map([], |row| {
                Ok(RegistrySkill {
                    provider_pack_id: row.get(13)?,
                    available: row.get(14)?,
                    skill_name: row.get(0)?,
                    source_ref: row.get(1)?,
                    source_type: source_type_from_storage(&row.get::<_, String>(2)?)?,
                    registry_path: row.get(3)?,
                    declared_version: row.get(4)?,
                    update_status: update_status_from_storage(&row.get::<_, String>(6)?)?,
                    managed_by: managed_by_from_storage(&row.get::<_, String>(7)?)?,
                    last_checked_at: option_timestamp_from_millis(row.get(8)?),
                    last_updated_at: option_timestamp_from_millis(row.get(9)?),
                    last_error: row.get(10)?,
                    created_at: timestamp_from_millis(row.get(11)?),
                    updated_at: timestamp_from_millis(row.get(12)?),
                })
            })
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)
    }

    fn upsert_registry_skill(&mut self, skill: &RegistrySkill) -> Result<(), SkillError> {
        upsert_skill(self.connection, skill)
    }
    fn delete_registry_skill(&mut self, skill_name: &str) -> Result<bool, SkillError> {
        let tx = self.connection.transaction().map_err(storage_error)?;
        // Assignments exist only for registered skills (logical FK, no cascade in DDL).
        tx.execute(
            "DELETE FROM agent_skill_assignments WHERE skill_name = ?1",
            params![skill_name],
        )
        .map_err(storage_error)?;
        let deleted_rows = tx
            .execute(
                "DELETE FROM registry_skills WHERE skill_name = ?1",
                params![skill_name],
            )
            .map_err(storage_error)?;
        tx.commit().map_err(storage_error)?;
        Ok(deleted_rows > 0)
    }

    fn list_assignments(&mut self) -> Result<Vec<AgentSkillAssignment>, SkillError> {
        let mut q = self
            .connection
            .prepare("SELECT agent_code,skill_name,enabled FROM agent_skill_assignments")
            .map_err(storage_error)?;
        q.query_map([], |r| {
            Ok(AgentSkillAssignment {
                agent_code: r.get(0)?,
                skill_name: r.get(1)?,
                enabled: r.get(2)?,
            })
        })
        .map_err(storage_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage_error)
    }
    fn list_pack_skill_assignment_summary(
        &mut self,
    ) -> Result<Vec<PackSkillAssignmentSummary>, SkillError> {
        let mut q = self
            .connection
            .prepare(
                "SELECT s.provider_pack_id, s.skill_name,
                        (SELECT COUNT(*) FROM agent_skill_assignments a
                         WHERE a.skill_name = s.skill_name AND a.enabled = 1)
                 FROM registry_skills s
                 WHERE s.provider_pack_id IS NOT NULL AND s.available = 1
                 ORDER BY s.provider_pack_id ASC, s.skill_name ASC",
            )
            .map_err(storage_error)?;
        q.query_map([], |r| {
            Ok(PackSkillAssignmentSummary {
                pack_id: r.get(0)?,
                skill_name: r.get(1)?,
                assigned_agent_count: r.get::<_, i64>(2)?.max(0) as usize,
            })
        })
        .map_err(storage_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage_error)
    }
    fn replace_agent_skills(&mut self, agent: &str, names: &[String]) -> Result<(), SkillError> {
        let tx = self.connection.transaction().map_err(storage_error)?;
        // Disabled rows are tombstones: scans must never restore a user's deselection.
        // `WHERE 1=1` keeps the upsert clause apart from the SELECT grammar.
        tx.execute("INSERT INTO agent_skill_assignments(agent_code,skill_name,enabled) SELECT ?1,skill_name,0 FROM registry_skills WHERE 1=1 ON CONFLICT(agent_code,skill_name) DO NOTHING",[agent]).map_err(storage_error)?;
        tx.execute(
            "UPDATE agent_skill_assignments SET enabled=0 WHERE agent_code=?1",
            [agent],
        )
        .map_err(storage_error)?;
        // Every requested skill must be available; the IN list is bound in Rust.
        if !names.is_empty() {
            let selected = InList::new(1, names.iter().map(String::as_str));
            let available = {
                let mut q = tx
                    .prepare(&format!(
                        "SELECT DISTINCT s.skill_name FROM registry_skills s WHERE s.available=1 AND s.skill_name IN ({})",
                        selected.placeholders()
                    ))
                    .map_err(storage_error)?;
                q.query_map(selected.params(), |r| r.get::<_, String>(0))
                    .map_err(storage_error)?
                    .collect::<Result<BTreeSet<_>, _>>()
                    .map_err(storage_error)?
            };
            if names.iter().any(|name| !available.contains(name)) {
                return Err(SkillError::Unavailable);
            }
            let mut insert = tx
                .prepare("INSERT INTO agent_skill_assignments(agent_code,skill_name,enabled) VALUES(?1,?2,1) ON CONFLICT(agent_code,skill_name) DO UPDATE SET enabled=1")
                .map_err(storage_error)?;
            for name in names {
                insert
                    .execute(params![agent, name])
                    .map_err(storage_error)?;
            }
        }
        tx.commit().map_err(storage_error)
    }
    fn replace_skill_agents(&mut self, name: &str, agents: &[String]) -> Result<(), SkillError> {
        let tx = self.connection.transaction().map_err(storage_error)?;
        let available: bool = tx
            .query_row(
                "SELECT available FROM registry_skills WHERE skill_name=?1",
                [name],
                |r| r.get(0),
            )
            .map_err(|_| SkillError::NotFound)?;
        if !available && !agents.is_empty() {
            return Err(SkillError::Unavailable);
        }
        tx.execute(
            "UPDATE agent_skill_assignments SET enabled=0 WHERE skill_name=?1",
            [name],
        )
        .map_err(storage_error)?;
        for agent in agents {
            tx.execute("INSERT INTO agent_skill_assignments VALUES(?1,?2,1) ON CONFLICT(agent_code,skill_name) DO UPDATE SET enabled=1",params![agent,name]).map_err(storage_error)?;
        }
        tx.commit().map_err(storage_error)
    }
    fn initialize_agent_skills(&mut self, agent: &str) -> Result<(), SkillError> {
        initialize_pack_skill_assignments(self.connection, &[agent.to_owned()])
    }
    fn delete_pack_skills(&mut self, pack: &str) -> Result<Vec<String>, SkillError> {
        let names = self
            .list_registry_skills()?
            .into_iter()
            .filter(|s| s.provider_pack_id.as_deref() == Some(pack))
            .map(|s| s.skill_name)
            .collect::<Vec<_>>();
        let tx = self.connection.transaction().map_err(storage_error)?;
        tx.execute(
            "DELETE FROM agent_skill_assignments WHERE skill_name IN (SELECT skill_name FROM registry_skills WHERE provider_pack_id=?1)",
            [pack],
        )
        .map_err(storage_error)?;
        tx.execute(
            "DELETE FROM registry_skills WHERE provider_pack_id=?1",
            [pack],
        )
        .map_err(storage_error)?;
        tx.commit().map_err(storage_error)?;
        Ok(names)
    }
}

fn upsert_skill(connection: &Connection, skill: &RegistrySkill) -> Result<(), SkillError> {
    connection
        .execute(
            "INSERT INTO registry_skills (
                    skill_name, source_ref, source_type, registry_path, declared_version,
                    compatibility, update_status, managed_by, last_checked_at, last_updated_at,
                    last_error, created_at, updated_at, provider_pack_id, available
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
                 ON CONFLICT(skill_name) DO UPDATE SET
                    provider_pack_id = excluded.provider_pack_id,
                    available = excluded.available,
                    source_ref = excluded.source_ref,
                    source_type = excluded.source_type,
                    registry_path = excluded.registry_path,
                    declared_version = excluded.declared_version,
                    compatibility = excluded.compatibility,
                    update_status = excluded.update_status,
                    managed_by = excluded.managed_by,
                    last_checked_at = excluded.last_checked_at,
                    last_updated_at = excluded.last_updated_at,
                    last_error = excluded.last_error,
                    updated_at = excluded.updated_at",
            params![
                skill.skill_name,
                skill.source_ref,
                source_type_to_storage(skill.source_type),
                skill.registry_path,
                skill.declared_version,
                Option::<String>::None,
                update_status_to_storage(skill.update_status),
                managed_by_to_storage(skill.managed_by),
                option_timestamp_to_millis(skill.last_checked_at.as_deref()),
                option_timestamp_to_millis(skill.last_updated_at.as_deref()),
                skill.last_error,
                timestamp_to_millis(&skill.created_at),
                timestamp_to_millis(&skill.updated_at),
                skill.provider_pack_id,
                skill.available,
            ],
        )
        .map_err(storage_error)?;
    Ok(())
}

fn source_type_to_storage(value: SkillSourceType) -> &'static str {
    match value {
        SkillSourceType::Marketplace => "Marketplace",
        SkillSourceType::GitHub => "GitHub",
        SkillSourceType::Git => "Git",
        SkillSourceType::Url => "Url",
        SkillSourceType::Local => "Local",
        SkillSourceType::Manual => "Manual",
        SkillSourceType::BuiltIn => "BuiltIn",
        SkillSourceType::MemAssist => "MemAssist",
    }
}

fn source_type_from_storage(value: &str) -> Result<SkillSourceType, rusqlite::Error> {
    match value {
        "Marketplace" => Ok(SkillSourceType::Marketplace),
        "GitHub" => Ok(SkillSourceType::GitHub),
        "Git" => Ok(SkillSourceType::Git),
        "Url" => Ok(SkillSourceType::Url),
        "Local" => Ok(SkillSourceType::Local),
        "Manual" => Ok(SkillSourceType::Manual),
        "BuiltIn" => Ok(SkillSourceType::BuiltIn),
        "MemAssist" => Ok(SkillSourceType::MemAssist),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

fn update_status_to_storage(value: SkillUpdateStatus) -> &'static str {
    match value {
        SkillUpdateStatus::Unknown => "Unknown",
        SkillUpdateStatus::UpToDate => "UpToDate",
        SkillUpdateStatus::UpdateAvailable => "UpdateAvailable",
        SkillUpdateStatus::Manual => "Manual",
        SkillUpdateStatus::Error => "Error",
    }
}

fn update_status_from_storage(value: &str) -> Result<SkillUpdateStatus, rusqlite::Error> {
    match value {
        "Unknown" => Ok(SkillUpdateStatus::Unknown),
        "UpToDate" => Ok(SkillUpdateStatus::UpToDate),
        "UpdateAvailable" => Ok(SkillUpdateStatus::UpdateAvailable),
        "Manual" => Ok(SkillUpdateStatus::Manual),
        "Error" => Ok(SkillUpdateStatus::Error),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

fn managed_by_to_storage(value: SkillManagedBy) -> &'static str {
    match value {
        SkillManagedBy::Cli => "Cli",
        SkillManagedBy::Manual => "Manual",
        SkillManagedBy::BuiltIn => "BuiltIn",
    }
}

fn managed_by_from_storage(value: &str) -> Result<SkillManagedBy, rusqlite::Error> {
    match value {
        "Cli" => Ok(SkillManagedBy::Cli),
        "Manual" => Ok(SkillManagedBy::Manual),
        "BuiltIn" => Ok(SkillManagedBy::BuiltIn),
        _ => Err(rusqlite::Error::InvalidQuery),
    }
}

fn storage_error(_error: rusqlite::Error) -> SkillError {
    SkillError::StorageFailure
}

impl SqliteSkillRegistryRepository {
    pub fn connect(database_url: &str) -> Result<Self, SkillError> {
        let connection = crate::adapters::outbound::persistence::sqlite::framework_storage::SharedDatabase::open(database_url).map_err(storage_error)?;
        let database_url = database_url.to_owned();
        connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql::initialize(&database_url, connection).map(|_| ())
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )?;
        Ok(Self { connection })
    }
}
impl SkillRegistryRepository for SqliteSkillRegistryRepository {
    fn list_registry_skills(&mut self) -> Result<Vec<RegistrySkill>, SkillError> {
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.list_registry_skills()
            },
            || SkillError::StorageFailure,
        )
    }
    fn upsert_registry_skill(&mut self, skill: &RegistrySkill) -> Result<(), SkillError> {
        let skill = skill.to_owned();
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.upsert_registry_skill(&skill)
            },
            || SkillError::StorageFailure,
        )
    }
    fn upsert_registry_skills(&mut self, skills: &[RegistrySkill]) -> Result<(), SkillError> {
        let skills = skills.to_vec();
        self.connection.call(
            move |connection| {
                let tx = super::framework_storage::business_transaction(
                    connection,
                    rusqlite::TransactionBehavior::Immediate,
                )
                .map_err(storage_error)?;
                for skill in skills {
                    upsert_skill(&tx, &skill)?;
                }
                tx.commit().map_err(storage_error)
            },
            || SkillError::StorageFailure,
        )
    }
    fn delete_registry_skill(&mut self, skill_name: &str) -> Result<bool, SkillError> {
        let skill_name = skill_name.to_owned();
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.delete_registry_skill(&skill_name)
            },
            || SkillError::StorageFailure,
        )
    }
    fn list_assignments(&mut self) -> Result<Vec<AgentSkillAssignment>, SkillError> {
        self.connection.call(
            move |connection| SqliteSkillRegistryRepositorySql { connection }.list_assignments(),
            || SkillError::StorageFailure,
        )
    }
    fn list_pack_skill_assignment_summary(
        &mut self,
    ) -> Result<Vec<PackSkillAssignmentSummary>, SkillError> {
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.list_pack_skill_assignment_summary()
            },
            || SkillError::StorageFailure,
        )
    }
    fn replace_agent_skills(&mut self, agent: &str, names: &[String]) -> Result<(), SkillError> {
        let agent = agent.to_owned();
        let names = names.to_owned();
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.replace_agent_skills(&agent, &names)
            },
            || SkillError::StorageFailure,
        )
    }
    fn replace_skill_agents(&mut self, name: &str, agents: &[String]) -> Result<(), SkillError> {
        let name = name.to_owned();
        let agents = agents.to_owned();
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.replace_skill_agents(&name, &agents)
            },
            || SkillError::StorageFailure,
        )
    }
    fn initialize_agents_skills(&mut self, agents: &[String]) -> Result<(), SkillError> {
        let agents = agents.to_owned();
        self.connection.call(
            move |connection| initialize_pack_skill_assignments(connection, &agents),
            || SkillError::StorageFailure,
        )
    }
    fn initialize_agent_skills(&mut self, agent: &str) -> Result<(), SkillError> {
        let agent = agent.to_owned();
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.initialize_agent_skills(&agent)
            },
            || SkillError::StorageFailure,
        )
    }
    fn delete_pack_skills(&mut self, pack: &str) -> Result<Vec<String>, SkillError> {
        let pack = pack.to_owned();
        self.connection.call(
            move |connection| {
                SqliteSkillRegistryRepositorySql { connection }.delete_pack_skills(&pack)
            },
            || SkillError::StorageFailure,
        )
    }
}

fn initialize_pack_skill_assignments(
    connection: &mut Connection,
    agents: &[String],
) -> Result<(), SkillError> {
    use crate::domain::computer_use::{CONTROLLERS, SKILL, is_skill};
    // Platform variants share the legacy pack id as a prefix.
    let tx = connection.transaction().map_err(storage_error)?;
    // The agents x pack-skills cross join runs in Rust: each pack skill is
    // read once and its enabled flag decided per agent before the insert.
    let pack_skills = {
        let mut q = tx
            .prepare(
                "SELECT skill_name,provider_pack_id,available FROM registry_skills
                 WHERE provider_pack_id IS NOT NULL",
            )
            .map_err(storage_error)?;
        q.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })
        .map_err(storage_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage_error)?
    };
    // Only compiled-in packs seed default grants for every agent. A platform
    // desktop (computer-use) package is the one exception: its skill defaults
    // are still granted to the primary controllers only, preserving the
    // computer-use isolation rule. Other externally installed packs stay
    // unassigned until a user explicitly grants them; existing rows are left
    // intact because the insert below is ON CONFLICT DO NOTHING.
    let pack_skills = pack_skills
        .into_iter()
        .filter(|(skill_name, provider_pack_id, _)| {
            provider_pack_id
                .as_deref()
                .is_some_and(|pack| {
                    is_builtin_capability_pack(pack) || is_skill(skill_name, Some(pack))
                })
        })
        .collect::<Vec<_>>();
    let mut insert = tx
        .prepare("INSERT INTO agent_skill_assignments(agent_code,skill_name,enabled) VALUES(?1,?2,?3) ON CONFLICT(agent_code,skill_name) DO NOTHING")
        .map_err(storage_error)?;
    for agent in agents {
        // Controllers keep computer-use skills enabled.
        let controller = CONTROLLERS.contains(&agent.as_str());
        for (skill_name, provider_pack_id, available) in &pack_skills {
            let computer_use = is_skill(skill_name, provider_pack_id.as_deref());
            let enabled = if computer_use && !controller {
                0
            } else {
                *available
            };
            insert
                .execute(params![agent, skill_name, enabled])
                .map_err(storage_error)?;
        }
    }
    drop(insert);
    // The same domain predicate selects the computer-use skills; only their
    // names reach the UPDATE, bound in chunks.
    let computer_use_skills: Vec<String> = {
        let mut q = tx
            .prepare("SELECT skill_name,provider_pack_id FROM registry_skills WHERE provider_pack_id IS NOT NULL OR skill_name=?1")
            .map_err(storage_error)?;
        let skills = q
            .query_map([SKILL], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
            })
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)?;
        skills
            .into_iter()
            .filter(|(skill_name, provider_pack_id)| {
                is_skill(skill_name, provider_pack_id.as_deref())
            })
            .map(|(skill_name, _)| skill_name)
            .collect()
    };
    for chunk in computer_use_skills.chunks(SKILL_LIST_CHUNK) {
        // Skill names first (?1..?n), then the two controllers (?n+1, ?n+2).
        let selected = InList::new(1, chunk.iter().map(String::as_str));
        let placeholders = selected.placeholders().to_owned();
        let controllers = chunk.len() + 1;
        let mut values = selected.into_values();
        values.extend(
            CONTROLLERS
                .iter()
                .map(|code| rusqlite::types::Value::Text((*code).to_owned())),
        );
        tx.execute(
            &format!(
                "UPDATE agent_skill_assignments SET enabled=0
                 WHERE enabled=1 AND agent_code NOT IN (?{controllers},?{}) AND skill_name IN ({placeholders})",
                controllers + 1,
            ),
            rusqlite::params_from_iter(values),
        )
        .map_err(storage_error)?;
    }
    tx.commit().map_err(storage_error)
}

/// Most skill names bound by one statement, next to the two controllers;
/// longer lists are split.
const SKILL_LIST_CHUNK: usize = 498;
