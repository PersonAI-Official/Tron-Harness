mod codecs;
mod connection;

use std::collections::BTreeMap;

use rusqlite::{Connection, params, params_from_iter};

use crate::{
    adapters::outbound::persistence::sqlite::in_lists::InList,
    application::agent::AgentManagementRepository,
    domain::agent::{
        AgentManagementError, ManagedAgentSource, PlatformInternalAgentConfig,
        SystemAgentModelCacheRecord, SystemAgentModelRecord, SystemAgentRegistryEntry,
        WorkspaceInternalAgentDefinition, WorkspaceInternalAgentMcpServerAssignment,
        WorkspaceInternalAgentPolicy, WorkspaceInternalAgentToolAssignment,
        WorkspaceSystemAgentPolicy,
    },
    shared::time::{
        option_timestamp_from_millis, option_timestamp_to_millis, timestamp_from_millis,
        timestamp_to_millis,
    },
};

use self::codecs::{
    mcp_access_mode_from_storage, mcp_access_mode_to_storage, runtime_type_from_storage,
    runtime_type_to_storage, storage_error, tool_assignment_mode_from_storage,
    tool_assignment_mode_to_storage,
};

struct SqliteAgentManagementRepositorySql<'a> {
    connection: &'a mut Connection,
}
pub struct SqliteAgentManagementRepository {
    connection: crate::adapters::outbound::persistence::sqlite::framework_storage::SharedDatabase,
}

// A PersonAI and a capability-pack agent share these records. Every owner must
// remove them inside its existing transaction: PersonAI before deleting its
// soul, capability packs on uninstall. Dependent rows are always cleared, even
// when the platform config row was already missing.
pub(super) fn delete_platform_internal_agent_records(
    connection: &Connection,
    agent_code: &str,
) -> rusqlite::Result<bool> {
    let removed = connection.execute(
        "DELETE FROM platform_internal_agent_configs WHERE agent_code = ?1",
        [agent_code],
    )?;
    for sql in [
        "DELETE FROM agent_skill_assignments WHERE agent_code=?1",
        "DELETE FROM workspace_internal_agent_mcp_server_assignments WHERE agent_code=?1",
        "DELETE FROM workspace_internal_agent_tool_assignments WHERE agent_code=?1",
        "DELETE FROM workspace_internal_agent_policies WHERE agent_code=?1",
        "DELETE FROM workspace_internal_agent_definitions WHERE agent_code=?1",
        "DELETE FROM agent_workspace_grants WHERE agent_code=?1",
        "DELETE FROM agent_workspace_grant_policies WHERE agent_code=?1",
    ] {
        connection.execute(sql, [agent_code])?;
    }
    Ok(removed > 0)
}

fn ensure_internal_agent_code_available(
    connection: &Connection,
    workspace_code: Option<&str>,
    agent_code: &str,
) -> Result<(), AgentManagementError> {
    // Global creation must not turn an existing local definition into an override.
    let exists: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM platform_internal_agent_configs WHERE agent_code = ?1)
         OR EXISTS(SELECT 1 FROM workspace_internal_agent_definitions
                   WHERE agent_code = ?1 AND (?2 IS NULL OR workspace_code = ?2))
         OR EXISTS(SELECT 1 FROM system_agent_registries WHERE agent_code = ?1)",
            params![agent_code, workspace_code],
            |row| row.get(0),
        )
        .map_err(storage_error)?;
    if exists {
        Err(AgentManagementError::InternalAgentCodeConflict)
    } else {
        Ok(())
    }
}

impl AgentManagementRepository for SqliteAgentManagementRepositorySql<'_> {
    fn assigned_agent_codes(
        &mut self,
        workspace: &str,
        agents: &[String],
    ) -> Result<Vec<String>, AgentManagementError> {
        if agents.is_empty() {
            return Ok(Vec::new());
        }
        // An agent is assigned when it has no grant policy at all or holds a
        // grant for this workspace. The IN list is bound in Rust and the
        // input order is kept by filtering in Rust instead of sorting in SQL.
        let selected = InList::new(2, agents.iter().map(String::as_str));
        let sql = format!(
            "SELECT p.agent_code,
                    EXISTS(SELECT 1 FROM agent_workspace_grants g WHERE g.agent_code=p.agent_code AND g.workspace_code=?1)
             FROM agent_workspace_grant_policies p WHERE p.agent_code IN ({})",
            selected.placeholders()
        );
        let mut values = vec![rusqlite::types::Value::Text(workspace.to_owned())];
        values.extend(selected.into_values());
        let mut q = self.connection.prepare(&sql).map_err(storage_error)?;
        let policies = q
            .query_map(params_from_iter(values), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, bool>(1)?))
            })
            .map_err(storage_error)?
            .collect::<Result<BTreeMap<_, _>, _>>()
            .map_err(storage_error)?;
        Ok(agents
            .iter()
            .filter(|agent| {
                policies
                    .get(*agent)
                    .is_none_or(|granted_for_workspace| *granted_for_workspace)
            })
            .cloned()
            .collect())
    }

    fn copy_initial_agent_skills(
        &mut self,
        from: &str,
        to: &str,
    ) -> Result<(), AgentManagementError> {
        use crate::domain::computer_use::{CONTROLLERS, is_skill};
        // Pack membership is decided in Rust through the domain predicate (the
        // former SQL pattern match), so the copy stays portable; controllers
        // keep computer-use skills enabled. Existing rows of `to` win.
        let tx = super::framework_storage::business_transaction(
            self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage_error)?;
        let copies: Vec<(String, i64, Option<String>)> = {
            let mut q = tx
                .prepare(
                    "SELECT a.skill_name,a.enabled,s.provider_pack_id
                     FROM agent_skill_assignments a JOIN registry_skills s ON s.skill_name=a.skill_name
                     WHERE a.agent_code=?1",
                )
                .map_err(storage_error)?;
            q.query_map([from], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)?
        };
        let controller = CONTROLLERS.contains(&to);
        let mut insert = tx
            .prepare("INSERT INTO agent_skill_assignments(agent_code,skill_name,enabled) VALUES(?1,?2,?3) ON CONFLICT(agent_code,skill_name) DO NOTHING")
            .map_err(storage_error)?;
        for (skill_name, enabled, provider_pack_id) in copies {
            let enabled = if !controller && is_skill(&skill_name, provider_pack_id.as_deref()) {
                0
            } else {
                enabled
            };
            insert
                .execute(params![to, skill_name, enabled])
                .map_err(storage_error)?;
        }
        drop(insert);
        tx.commit().map_err(storage_error)
    }

    fn list_assistant_codes(&mut self) -> Result<Vec<String>, AgentManagementError> {
        let mut q = self
            .connection
            .prepare("SELECT assistant_code FROM assistants")
            .map_err(storage_error)?;
        q.query_map([], |r| r.get(0))
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)
    }

    fn replace_workspace_resource_assignments(
        &mut self,
        policy: &WorkspaceInternalAgentPolicy,
        mcp: bool,
        codes: &[String],
    ) -> Result<(), AgentManagementError> {
        let tx = self.connection.transaction().map_err(storage_error)?;
        let (table, column) = if mcp {
            (
                "workspace_internal_agent_mcp_server_assignments",
                "server_code",
            )
        } else {
            ("workspace_internal_agent_tool_assignments", "tool_code")
        };
        tx.execute(
            &format!("DELETE FROM {table} WHERE workspace_code=?1 AND agent_code=?2"),
            params![policy.workspace_code, policy.agent_code],
        )
        .map_err(storage_error)?;
        for code in codes {
            tx.execute(&format!("INSERT INTO {table}(workspace_code,agent_code,{column},created_at,updated_at) VALUES(?1,?2,?3,?4,?4)"),params![policy.workspace_code,policy.agent_code,code,chrono::Utc::now().timestamp_millis()]).map_err(storage_error)?;
        }
        tx.execute(
            "INSERT INTO workspace_internal_agent_policies (
                    workspace_code,
                    agent_code,
                    tool_assignment_mode,
                    mcp_access_mode,
                    max_steps,
                    max_tool_calls,
                    max_parallel_tool_calls,
                    created_at,
                    updated_at,
                    overridden_fields, selected_category_codes
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(workspace_code, agent_code) DO UPDATE SET
                    tool_assignment_mode = excluded.tool_assignment_mode,
                    mcp_access_mode = excluded.mcp_access_mode,
                    max_steps = excluded.max_steps,
                    max_tool_calls = excluded.max_tool_calls,
                    max_parallel_tool_calls = excluded.max_parallel_tool_calls,
                    overridden_fields = excluded.overridden_fields,
                    selected_category_codes = excluded.selected_category_codes,
                    updated_at = excluded.updated_at",
            params![
                policy.workspace_code,
                policy.agent_code,
                tool_assignment_mode_to_storage(policy.tool_assignment_mode),
                mcp_access_mode_to_storage(policy.mcp_access_mode),
                policy.max_steps,
                policy.max_tool_calls,
                policy.max_parallel_tool_calls,
                timestamp_to_millis(&policy.created_at),
                timestamp_to_millis(&policy.updated_at),
                serde_json::to_string(&policy.overridden_fields)
                    .map_err(|_| AgentManagementError::StorageFailure)?,
                serde_json::to_string(&policy.selected_category_codes)
                    .map_err(|_| AgentManagementError::StorageFailure)?,
            ],
        )
        .map_err(storage_error)?;
        tx.commit().map_err(storage_error)
    }

    fn list_internal_agent_groups(
        &mut self,
        scope: &str,
    ) -> Result<Vec<String>, AgentManagementError> {
        self.connection
            .prepare("SELECT name FROM internal_agent_groups WHERE scope_code = ?1 ORDER BY name")
            .map_err(storage_error)?
            .query_map([scope], |row| row.get(0))
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)
    }
    fn save_internal_agent_group(
        &mut self,
        scope: &str,
        name: &str,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "INSERT INTO internal_agent_groups(scope_code, name) VALUES (?1, ?2) ON CONFLICT(scope_code, name) DO NOTHING",
                params![scope, name],
            )
            .map_err(storage_error)?;
        Ok(())
    }
    fn delete_internal_agent_group(
        &mut self,
        scope: &str,
        name: &str,
    ) -> Result<bool, AgentManagementError> {
        self.connection
            .execute(
                "DELETE FROM internal_agent_groups WHERE scope_code = ?1 AND name = ?2",
                params![scope, name],
            )
            .map(|count| count > 0)
            .map_err(storage_error)
    }

    fn list_tool_permissions(
        &mut self,
    ) -> Result<Vec<tron_harness_capability::ToolPermissionSetting>, AgentManagementError> {
        let mut statement = self
            .connection
            .prepare("SELECT config_json FROM platform_tool_permissions ORDER BY tool_code")
            .map_err(storage_error)?;
        statement
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(storage_error)?
            .map(|r| {
                serde_json::from_str(&r.map_err(storage_error)?)
                    .map_err(|_| AgentManagementError::StorageFailure)
            })
            .collect()
    }
    fn replace_tool_permissions(
        &mut self,
        settings: &[tron_harness_capability::ToolPermissionSetting],
    ) -> Result<(), AgentManagementError> {
        let tx = super::framework_storage::business_transaction(
            self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage_error)?;
        tx.execute("DELETE FROM platform_tool_permissions", [])
            .map_err(storage_error)?;
        for s in settings {
            let json =
                serde_json::to_string(s).map_err(|_| AgentManagementError::StorageFailure)?;
            tx.execute(
                "INSERT INTO platform_tool_permissions VALUES(?1,?2)",
                params![s.tool_code, json],
            )
            .map_err(storage_error)?;
        }
        tx.commit().map_err(storage_error)
    }
    fn native_tool_config(&mut self) -> Result<Option<String>, AgentManagementError> {
        let mut statement = self
            .connection
            .prepare("SELECT config_json FROM platform_native_tool_config WHERE id = 1")
            .map_err(storage_error)?;
        let mut rows = statement.query([]).map_err(storage_error)?;
        rows.next()
            .map_err(storage_error)?
            .map(|row| row.get::<_, String>(0).map_err(storage_error))
            .transpose()
    }
    fn replace_native_tool_config(
        &mut self,
        config_json: &str,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "INSERT INTO platform_native_tool_config(id, config_json, updated_at)
                 VALUES(1, ?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET
                    config_json = excluded.config_json,
                    updated_at = excluded.updated_at",
                params![config_json, chrono::Utc::now().timestamp_millis()],
            )
            .map_err(storage_error)?;
        Ok(())
    }
    fn list_discovered_tools(
        &mut self,
    ) -> Result<Vec<crate::domain::agent::ToolCatalogRecord>, AgentManagementError> {
        let mut statement = self
            .connection
            .prepare("SELECT config_json FROM platform_discovered_tools ORDER BY tool_code")
            .map_err(storage_error)?;
        statement
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(storage_error)?
            .map(|r| {
                serde_json::from_str(&r.map_err(storage_error)?)
                    .map_err(|_| AgentManagementError::StorageFailure)
            })
            .collect()
    }
    fn remember_discovered_tool(
        &mut self,
        tool: &crate::domain::agent::ToolCatalogRecord,
    ) -> Result<(), AgentManagementError> {
        let json = serde_json::to_string(tool).map_err(|_| AgentManagementError::StorageFailure)?;
        self.connection.execute("INSERT INTO platform_discovered_tools VALUES(?1,?2) ON CONFLICT(tool_code) DO UPDATE SET config_json=excluded.config_json WHERE config_json<>excluded.config_json",params![tool.tool_code,json]).map_err(storage_error)?;
        Ok(())
    }
    fn forget_discovered_tools(
        &mut self,
        tool_codes: &[String],
    ) -> Result<(), AgentManagementError> {
        delete_by_tool_codes(self.connection, "platform_discovered_tools", tool_codes)
    }
    fn forget_tool_permissions(
        &mut self,
        tool_codes: &[String],
    ) -> Result<(), AgentManagementError> {
        delete_by_tool_codes(self.connection, "platform_tool_permissions", tool_codes)
    }

    fn agent_workspace_grants(
        &mut self,
        agent: &str,
    ) -> Result<Option<Vec<String>>, AgentManagementError> {
        let explicit: bool = self
            .connection
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_workspace_grant_policies WHERE agent_code=?1)",
                [agent],
                |row| row.get(0),
            )
            .map_err(storage_error)?;
        if !explicit {
            return Ok(None);
        }
        let mut statement = self.connection.prepare("SELECT workspace_code FROM agent_workspace_grants WHERE agent_code=?1 ORDER BY workspace_code").map_err(storage_error)?;
        statement
            .query_map([agent], |row| row.get(0))
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map(Some)
            .map_err(storage_error)
    }
    fn replace_agent_workspace_grants(
        &mut self,
        agent: &str,
        workspaces: &[String],
    ) -> Result<(), AgentManagementError> {
        let tx = super::framework_storage::business_transaction(
            self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage_error)?;
        tx.execute(
            "INSERT INTO agent_workspace_grant_policies(agent_code) VALUES(?1) ON CONFLICT(agent_code) DO NOTHING",
            [agent],
        )
        .map_err(storage_error)?;
        tx.execute(
            "DELETE FROM agent_workspace_grants WHERE agent_code=?1",
            [agent],
        )
        .map_err(storage_error)?;
        for workspace in workspaces {
            tx.execute(
                "INSERT INTO agent_workspace_grants VALUES(?1,?2)",
                params![agent, workspace],
            )
            .map_err(storage_error)?;
        }
        tx.commit().map_err(storage_error)
    }

    fn insert_platform_internal_agent_config(
        &mut self,
        config: &PlatformInternalAgentConfig,
    ) -> Result<(), AgentManagementError> {
        let json =
            serde_json::to_string(config).map_err(|_| AgentManagementError::StorageFailure)?;
        let transaction = self.connection.transaction().map_err(storage_error)?;
        ensure_internal_agent_code_available(&transaction, None, &config.agent_code)?;
        transaction.execute(
            "INSERT INTO platform_internal_agent_configs (agent_code, config_json) VALUES (?1, ?2)",
            params![config.agent_code, json],
        ).map_err(storage_error)?;
        transaction
            .execute(
                "INSERT INTO agent_workspace_grant_policies VALUES(?1)",
                [&config.agent_code],
            )
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)
    }

    fn insert_workspace_internal_agent_definition(
        &mut self,
        definition: &WorkspaceInternalAgentDefinition,
    ) -> Result<(), AgentManagementError> {
        let transaction = self.connection.transaction().map_err(storage_error)?;
        ensure_internal_agent_code_available(
            &transaction,
            Some(&definition.workspace_code),
            &definition.agent_code,
        )?;
        transaction
            .execute(
                "INSERT INTO workspace_internal_agent_definitions
             (workspace_code, agent_code, name, role_prompt, created_at, updated_at, avatar_id, group_name, candidate_model_codes_json, description)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    definition.workspace_code,
                    definition.agent_code,
                    definition.name,
                    definition.role_prompt,
                    timestamp_to_millis(&definition.created_at),
                    timestamp_to_millis(&definition.updated_at),
                    definition.avatar_id,
                    definition.group_name,
                    serde_json::to_string(&definition.candidate_model_codes).map_err(|_| AgentManagementError::StorageFailure)?, definition.description
                ],
            )
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)
    }

    fn list_platform_internal_agent_configs(
        &mut self,
    ) -> Result<Vec<PlatformInternalAgentConfig>, AgentManagementError> {
        // A PersonAI soul owns the display name of its agent; merge it here in
        // Rust instead of patching the stored configuration in SQL.
        let mut statement = self
            .connection
            .prepare("SELECT a.config_json, s.name FROM platform_internal_agent_configs a LEFT JOIN assistant_souls s ON s.assistant_code=a.agent_code ORDER BY a.agent_code")
            .map_err(storage_error)?;
        let rows = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .map_err(storage_error)?;
        rows.map(|row| {
            let (json, soul_name) = row.map_err(storage_error)?;
            let mut config: PlatformInternalAgentConfig =
                serde_json::from_str(&json).map_err(|_| AgentManagementError::StorageFailure)?;
            if let Some(name) = soul_name.filter(|name| !name.is_empty()) {
                config.name = name;
            }
            Ok(config)
        })
        .collect()
    }
    fn upsert_platform_internal_agent_config(
        &mut self,
        config: &PlatformInternalAgentConfig,
    ) -> Result<(), AgentManagementError> {
        let json =
            serde_json::to_string(config).map_err(|_| AgentManagementError::StorageFailure)?;
        self.connection.execute("INSERT INTO platform_internal_agent_configs (agent_code, config_json) VALUES (?1, ?2)
            ON CONFLICT(agent_code) DO UPDATE SET config_json = excluded.config_json", params![config.agent_code, json]).map_err(storage_error)?;
        Ok(())
    }
    fn delete_platform_internal_agent_config(
        &mut self,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let transaction = super::framework_storage::business_transaction(
            self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage_error)?;
        let removed = delete_platform_internal_agent_records(&transaction, agent_code)
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)?;
        Ok(removed)
    }
    fn delete_workspace_internal_agent(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let transaction = super::framework_storage::business_transaction(
            self.connection,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(storage_error)?;
        let removed = transaction
            .execute(
                "DELETE FROM workspace_internal_agent_definitions WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        if removed == 0 {
            return Ok(false);
        }
        transaction
            .execute(
                "DELETE FROM workspace_internal_agent_mcp_server_assignments WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        transaction
            .execute(
                "DELETE FROM workspace_internal_agent_tool_assignments WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        transaction
            .execute(
                "DELETE FROM workspace_internal_agent_policies WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)?;
        Ok(true)
    }
    fn delete_workspace_internal_agent_definition(
        &mut self,
        workspace: &str,
        agent: &str,
    ) -> Result<(), AgentManagementError> {
        self.connection.execute("DELETE FROM workspace_internal_agent_definitions WHERE workspace_code = ?1 AND agent_code = ?2", params![workspace, agent]).map_err(storage_error)?;
        Ok(())
    }
    fn list_workspace_internal_agent_definitions(
        &mut self,
        workspace_code: &str,
    ) -> Result<Vec<WorkspaceInternalAgentDefinition>, AgentManagementError> {
        self.list_workspace_internal_agent_definitions_batch(&[workspace_code.to_owned()])
    }
    fn list_workspace_internal_agent_definitions_batch(
        &mut self,
        workspaces: &[String],
    ) -> Result<Vec<WorkspaceInternalAgentDefinition>, AgentManagementError> {
        if workspaces.is_empty() {
            return Ok(Vec::new());
        }
        let selected = InList::new(1, workspaces.iter().map(String::as_str));
        let mut statement = self
            .connection
            .prepare(&format!(
                "SELECT workspace_code, agent_code, name, role_prompt, created_at, updated_at, avatar_id, group_name, candidate_model_codes_json, description
             FROM workspace_internal_agent_definitions WHERE workspace_code IN ({})
             ORDER BY created_at, agent_code",
                selected.placeholders()
            ))
            .map_err(storage_error)?;
        statement
            .query_map(selected.params(), |row| {
                Ok(WorkspaceInternalAgentDefinition {
                    workspace_code: row.get(0)?,
                    agent_code: row.get(1)?,
                    avatar_id: row.get(6)?,
                    group_name: row.get(7)?,
                    candidate_model_codes: serde_json::from_str(&row.get::<_, String>(8)?)
                        .map_err(|error| {
                            rusqlite::Error::FromSqlConversionFailure(
                                8,
                                rusqlite::types::Type::Text,
                                Box::new(error),
                            )
                        })?,
                    name: row.get(2)?,
                    description: row.get(9)?,
                    role_prompt: row.get(3)?,
                    created_at: timestamp_from_millis(row.get(4)?),
                    updated_at: timestamp_from_millis(row.get(5)?),
                })
            })
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)
    }

    fn upsert_workspace_internal_agent_definition(
        &mut self,
        definition: &WorkspaceInternalAgentDefinition,
    ) -> Result<(), AgentManagementError> {
        self.connection.execute(
            "INSERT INTO workspace_internal_agent_definitions
             (workspace_code, agent_code, name, role_prompt, created_at, updated_at, avatar_id, group_name, candidate_model_codes_json, description)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(workspace_code, agent_code) DO UPDATE SET
             name = excluded.name, description = excluded.description, role_prompt = excluded.role_prompt, avatar_id = excluded.avatar_id, group_name = excluded.group_name, candidate_model_codes_json = excluded.candidate_model_codes_json, updated_at = excluded.updated_at",
            params![definition.workspace_code, definition.agent_code, definition.name,
                definition.role_prompt, timestamp_to_millis(&definition.created_at),
                timestamp_to_millis(&definition.updated_at), definition.avatar_id, definition.group_name, serde_json::to_string(&definition.candidate_model_codes).map_err(|_| AgentManagementError::StorageFailure)?, definition.description],
        ).map_err(storage_error)?;
        Ok(())
    }
    fn insert_system_agent(
        &mut self,
        agent: &SystemAgentRegistryEntry,
    ) -> Result<(), AgentManagementError> {
        let inserted = self.connection.execute(
            "INSERT INTO system_agent_registries (agent_code,name,description,runtime_type,command_name,source,enabled,available,last_scanned_at,last_seen_at,last_error,base_agent_code,model_id,reasoning_effort,avatar_id,fast_mode)
             SELECT ?1,?2,?3,?4,?5,'SYSTEM',?6,?7,?8,?9,?10,?11,?12,?13,?14,?15
             WHERE NOT EXISTS(SELECT 1 FROM system_agent_registries WHERE agent_code=?1)
               AND NOT EXISTS(SELECT 1 FROM platform_internal_agent_configs WHERE agent_code=?1)
               AND NOT EXISTS(SELECT 1 FROM workspace_internal_agent_definitions WHERE agent_code=?1)",
            params![agent.agent_code, agent.name, agent.description, runtime_type_to_storage(agent.runtime_type), agent.command_name, i64::from(agent.enabled), i64::from(agent.available), option_timestamp_to_millis(agent.last_scanned_at.as_deref()), option_timestamp_to_millis(agent.last_seen_at.as_deref()), agent.last_error, agent.base_agent_code, agent.model_id, agent.reasoning_effort.map(|effort| effort.storage_value()), agent.avatar_id, i64::from(agent.fast_mode)]
        ).map_err(storage_error)?;
        if inserted == 0 {
            return Err(AgentManagementError::InternalAgentCodeConflict);
        }
        Ok(())
    }

    fn list_system_agents(
        &mut self,
    ) -> Result<Vec<SystemAgentRegistryEntry>, AgentManagementError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT agent_code, name, description, runtime_type, command_name, source, enabled, available, last_scanned_at, last_seen_at, last_error, base_agent_code, model_id, reasoning_effort, avatar_id, fast_mode
                 FROM system_agent_registries
                 ORDER BY agent_code ASC",
            )
            .map_err(storage_error)?;
        statement
            .query_map([], |row| {
                Ok(SystemAgentRegistryEntry {
                    fast_mode: row.get::<_, i64>(15)? != 0,
                    reasoning_effort: row
                        .get::<_, Option<String>>(13)?
                        .as_deref()
                        .and_then(crate::domain::reasoning::ReasoningEffort::from_storage_value),
                    avatar_id: row.get(14)?,
                    agent_code: row.get(0)?,
                    base_agent_code: row.get(11)?,
                    model_id: row.get(12)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    runtime_type: runtime_type_from_storage(&row.get::<_, String>(3)?),
                    command_name: row.get(4)?,
                    source: match row.get::<_, String>(5)?.as_str() {
                        "SYSTEM" => ManagedAgentSource::System,
                        _ => ManagedAgentSource::System,
                    },
                    enabled: row.get::<_, i64>(6)? != 0,
                    available: row.get::<_, i64>(7)? != 0,
                    last_scanned_at: option_timestamp_from_millis(row.get(8)?),
                    last_seen_at: option_timestamp_from_millis(row.get(9)?),
                    last_error: row.get(10)?,
                })
            })
            .map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)
    }

    fn upsert_system_agent(
        &mut self,
        agent: &SystemAgentRegistryEntry,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "INSERT INTO system_agent_registries (
                    agent_code,
                    name,
                    description,
                    runtime_type,
                    command_name,
                    source,
                    enabled,
                    available,
                    last_scanned_at,
                    last_seen_at,
                    last_error,
                    base_agent_code,
                    model_id,
                    reasoning_effort,
                    avatar_id,
                    fast_mode
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                 ON CONFLICT(agent_code) DO UPDATE SET
                    name = excluded.name,
                    description = excluded.description,
                    runtime_type = excluded.runtime_type,
                    command_name = excluded.command_name,
                    source = excluded.source,
                    enabled = excluded.enabled,
                    available = excluded.available,
                    last_scanned_at = excluded.last_scanned_at,
                    last_seen_at = excluded.last_seen_at,
                    last_error = excluded.last_error,
                    base_agent_code = excluded.base_agent_code,
                    model_id = excluded.model_id,
                    reasoning_effort = excluded.reasoning_effort,
                    avatar_id = excluded.avatar_id,
                    fast_mode = excluded.fast_mode",
                params![
                    agent.agent_code,
                    agent.name,
                    agent.description,
                    runtime_type_to_storage(agent.runtime_type),
                    agent.command_name,
                    "SYSTEM",
                    i64::from(agent.enabled),
                    i64::from(agent.available),
                    option_timestamp_to_millis(agent.last_scanned_at.as_deref()),
                    option_timestamp_to_millis(agent.last_seen_at.as_deref()),
                    agent.last_error,
                    agent.base_agent_code,
                    agent.model_id,
                    agent.reasoning_effort.map(|effort| effort.storage_value()),
                    agent.avatar_id,
                    i64::from(agent.fast_mode),
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    fn delete_system_agent(&mut self, agent_code: &str) -> Result<bool, AgentManagementError> {
        let transaction = crate::adapters::outbound::persistence::sqlite::framework_storage::business_transaction(&self.connection, rusqlite::TransactionBehavior::Immediate).map_err(storage_error)?;
        transaction
            .execute(
                "DELETE FROM agent_workspace_grants WHERE agent_code = ?1 AND EXISTS (SELECT 1 FROM system_agent_registries WHERE agent_code = ?1 AND base_agent_code IS NOT NULL)",
                [agent_code],
            )
            .map_err(storage_error)?;
        transaction
            .execute(
                "DELETE FROM agent_workspace_grant_policies WHERE agent_code = ?1 AND EXISTS (SELECT 1 FROM system_agent_registries WHERE agent_code = ?1 AND base_agent_code IS NOT NULL)",
                [agent_code],
            )
            .map_err(storage_error)?;
        transaction
            .execute(
                "DELETE FROM workspace_system_agent_policies WHERE agent_code = ?1",
                [agent_code],
            )
            .map_err(storage_error)?;
        let deleted = transaction
            .execute(
                "DELETE FROM system_agent_registries WHERE agent_code = ?1",
                [agent_code],
            )
            .map_err(storage_error)?;
        transaction.commit().map_err(storage_error)?;
        Ok(deleted > 0)
    }

    fn get_system_agent_model_cache(
        &mut self,
        agent_code: &str,
        config_identity: &str,
    ) -> Result<Option<SystemAgentModelCacheRecord>, AgentManagementError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT agent_code, config_identity, models_json, cli_version, external_cache_identity, binary_signature, fetched_at, updated_at
                 FROM system_agent_model_caches
                 WHERE agent_code = ?1 AND config_identity = ?2",
            )
            .map_err(storage_error)?;
        let mut rows = statement
            .query(params![agent_code, config_identity])
            .map_err(storage_error)?;
        let Some(row) = rows.next().map_err(storage_error)? else {
            return Ok(None);
        };
        let models_json: String = row.get(2).map_err(storage_error)?;
        let models: Vec<SystemAgentModelRecord> =
            serde_json::from_str(&models_json).map_err(|_| AgentManagementError::StorageFailure)?;
        Ok(Some(SystemAgentModelCacheRecord {
            agent_code: row.get(0).map_err(storage_error)?,
            config_identity: row.get(1).map_err(storage_error)?,
            models,
            cli_version: row.get(3).map_err(storage_error)?,
            external_cache_identity: row.get(4).map_err(storage_error)?,
            binary_signature: row.get(5).map_err(storage_error)?,
            fetched_at: row.get(6).map_err(storage_error)?,
            updated_at: row.get(7).map_err(storage_error)?,
        }))
    }

    fn upsert_system_agent_model_cache(
        &mut self,
        record: &SystemAgentModelCacheRecord,
    ) -> Result<(), AgentManagementError> {
        let models_json = serde_json::to_string(&record.models)
            .map_err(|_| AgentManagementError::StorageFailure)?;
        self.connection
            .execute(
                "INSERT INTO system_agent_model_caches (
                    agent_code,
                    config_identity,
                    models_json,
                    cli_version,
                    external_cache_identity,
                    binary_signature,
                    fetched_at,
                    updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(agent_code, config_identity) DO UPDATE SET
                    models_json = excluded.models_json,
                    cli_version = COALESCE(excluded.cli_version, system_agent_model_caches.cli_version),
                    external_cache_identity = COALESCE(excluded.external_cache_identity, system_agent_model_caches.external_cache_identity),
                    binary_signature = COALESCE(excluded.binary_signature, system_agent_model_caches.binary_signature),
                    fetched_at = excluded.fetched_at,
                    updated_at = excluded.updated_at",
                params![
                    record.agent_code,
                    record.config_identity,
                    models_json,
                    record.cli_version,
                    record.external_cache_identity,
                    record.binary_signature,
                    record.fetched_at,
                    record.updated_at,
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    fn find_system_agent_cli_version_by_signature(
        &mut self,
        agent_code: &str,
        binary_signature: &str,
    ) -> Result<Option<String>, AgentManagementError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT cli_version
                 FROM system_agent_model_caches
                 WHERE agent_code = ?1 AND binary_signature = ?2 AND cli_version IS NOT NULL
                 ORDER BY updated_at DESC
                 LIMIT 1",
            )
            .map_err(storage_error)?;
        let mut rows = statement
            .query(params![agent_code, binary_signature])
            .map_err(storage_error)?;
        rows.next()
            .map_err(storage_error)?
            .map(|row| row.get::<_, String>(0).map_err(storage_error))
            .transpose()
    }

    fn find_system_agent_config_by_external_identity(
        &mut self,
        agent_code: &str,
        external_cache_identity: &str,
    ) -> Result<Option<String>, AgentManagementError> {
        let mut statement = self
            .connection
            .prepare(
                "SELECT config_identity
                 FROM system_agent_model_caches
                 WHERE agent_code = ?1 AND external_cache_identity = ?2
                 ORDER BY updated_at DESC
                 LIMIT 1",
            )
            .map_err(storage_error)?;
        let mut rows = statement
            .query(params![agent_code, external_cache_identity])
            .map_err(storage_error)?;
        rows.next()
            .map_err(storage_error)?
            .map(|row| row.get::<_, String>(0).map_err(storage_error))
            .transpose()
    }

    fn list_workspace_system_policies(
        &mut self,
        workspace_code: Option<&str>,
    ) -> Result<Vec<WorkspaceSystemAgentPolicy>, AgentManagementError> {
        let sql = if workspace_code.is_some() {
            "SELECT workspace_code, agent_code, enabled, created_at, updated_at
             FROM workspace_system_agent_policies
             WHERE workspace_code = ?1
             ORDER BY agent_code ASC"
        } else {
            "SELECT workspace_code, agent_code, enabled, created_at, updated_at
             FROM workspace_system_agent_policies
             ORDER BY workspace_code ASC, agent_code ASC"
        };
        let mut statement = self.connection.prepare(sql).map_err(storage_error)?;
        let mapper = |row: &rusqlite::Row<'_>| {
            Ok(WorkspaceSystemAgentPolicy {
                workspace_code: row.get(0)?,
                agent_code: row.get(1)?,
                enabled: row.get::<_, i64>(2)? != 0,
                created_at: timestamp_from_millis(row.get(3)?),
                updated_at: timestamp_from_millis(row.get(4)?),
            })
        };
        let rows = match workspace_code {
            Some(workspace_code) => statement.query_map([workspace_code], mapper),
            None => statement.query_map([], mapper),
        }
        .map_err(storage_error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(storage_error)
    }

    fn upsert_workspace_system_policy(
        &mut self,
        policy: &WorkspaceSystemAgentPolicy,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "INSERT INTO workspace_system_agent_policies (
                    workspace_code,
                    agent_code,
                    enabled,
                    created_at,
                    updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(workspace_code, agent_code) DO UPDATE SET
                    enabled = excluded.enabled,
                    updated_at = excluded.updated_at",
                params![
                    policy.workspace_code,
                    policy.agent_code,
                    i64::from(policy.enabled),
                    timestamp_to_millis(&policy.created_at),
                    timestamp_to_millis(&policy.updated_at),
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    fn delete_workspace_system_policy(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let deleted = self
            .connection
            .execute(
                "DELETE FROM workspace_system_agent_policies
                 WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        Ok(deleted > 0)
    }

    fn list_workspace_internal_agent_policies(
        &mut self,
        workspace_code: Option<&str>,
    ) -> Result<Vec<WorkspaceInternalAgentPolicy>, AgentManagementError> {
        let sql = match workspace_code {
            Some(_workspace_code) => {
                "SELECT workspace_code, agent_code, tool_assignment_mode, mcp_access_mode, max_steps, max_tool_calls, max_parallel_tool_calls, created_at, updated_at, overridden_fields, selected_category_codes
                 FROM workspace_internal_agent_policies
                 WHERE workspace_code = ?1
                 ORDER BY agent_code ASC"
            }
            None => {
                "SELECT workspace_code, agent_code, tool_assignment_mode, mcp_access_mode, max_steps, max_tool_calls, max_parallel_tool_calls, created_at, updated_at, overridden_fields, selected_category_codes
                 FROM workspace_internal_agent_policies
                 ORDER BY workspace_code ASC, agent_code ASC"
            }
        };
        let mut statement = self.connection.prepare(sql).map_err(storage_error)?;
        let map_row = |row: &rusqlite::Row<'_>| {
            Ok(WorkspaceInternalAgentPolicy {
                workspace_code: row.get(0)?,
                agent_code: row.get(1)?,
                tool_assignment_mode: tool_assignment_mode_from_storage(row.get::<_, String>(2)?),
                selected_category_codes: serde_json::from_str(&row.get::<_, String>(10)?).map_err(
                    |e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            10,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    },
                )?,
                mcp_access_mode: mcp_access_mode_from_storage(row.get::<_, String>(3)?),
                max_steps: row.get(4)?,
                max_tool_calls: row.get(5)?,
                max_parallel_tool_calls: row.get(6)?,
                created_at: timestamp_from_millis(row.get(7)?),
                updated_at: timestamp_from_millis(row.get(8)?),
                overridden_fields: serde_json::from_str(&row.get::<_, String>(9)?).map_err(
                    |e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            9,
                            rusqlite::types::Type::Text,
                            Box::new(e),
                        )
                    },
                )?,
            })
        };
        let rows = if let Some(workspace_code) = workspace_code {
            statement.query_map(params![workspace_code], map_row)
        } else {
            statement.query_map(params![], map_row)
        };
        rows.map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)
    }

    fn upsert_workspace_internal_agent_policy(
        &mut self,
        policy: &WorkspaceInternalAgentPolicy,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "INSERT INTO workspace_internal_agent_policies (
                    workspace_code,
                    agent_code,
                    tool_assignment_mode,
                    mcp_access_mode,
                    max_steps,
                    max_tool_calls,
                    max_parallel_tool_calls,
                    created_at,
                    updated_at,
                    overridden_fields, selected_category_codes
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(workspace_code, agent_code) DO UPDATE SET
                    tool_assignment_mode = excluded.tool_assignment_mode,
                    mcp_access_mode = excluded.mcp_access_mode,
                    max_steps = excluded.max_steps,
                    max_tool_calls = excluded.max_tool_calls,
                    max_parallel_tool_calls = excluded.max_parallel_tool_calls,
                    overridden_fields = excluded.overridden_fields,
                    selected_category_codes = excluded.selected_category_codes,
                    updated_at = excluded.updated_at",
                params![
                    policy.workspace_code,
                    policy.agent_code,
                    tool_assignment_mode_to_storage(policy.tool_assignment_mode),
                    mcp_access_mode_to_storage(policy.mcp_access_mode),
                    policy.max_steps,
                    policy.max_tool_calls,
                    policy.max_parallel_tool_calls,
                    timestamp_to_millis(&policy.created_at),
                    timestamp_to_millis(&policy.updated_at),
                    serde_json::to_string(&policy.overridden_fields)
                        .map_err(|_| AgentManagementError::StorageFailure)?,
                    serde_json::to_string(&policy.selected_category_codes)
                        .map_err(|_| AgentManagementError::StorageFailure)?,
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    fn delete_workspace_internal_agent_policy(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let tx = self.connection.transaction().map_err(storage_error)?;
        // Assignment rows reference the policy logically; delete them first.
        for table in [
            "workspace_internal_agent_mcp_server_assignments",
            "workspace_internal_agent_tool_assignments",
        ] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE workspace_code = ?1 AND agent_code = ?2"),
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        }
        let deleted = tx
            .execute(
                "DELETE FROM workspace_internal_agent_policies
                 WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        tx.commit().map_err(storage_error)?;
        Ok(deleted > 0)
    }

    fn list_workspace_internal_agent_tool_assignments(
        &mut self,
        workspace_code: Option<&str>,
        agent_code: Option<&str>,
    ) -> Result<Vec<WorkspaceInternalAgentToolAssignment>, AgentManagementError> {
        let (sql, arguments): (&str, Option<Vec<&str>>) = match (workspace_code, agent_code) {
            (Some(workspace_code), Some(agent_code)) => (
                "SELECT workspace_code, agent_code, tool_code, created_at, updated_at
                 FROM workspace_internal_agent_tool_assignments
                WHERE workspace_code = ?1 AND agent_code = ?2
                ORDER BY tool_code ASC",
                Some(vec![workspace_code, agent_code]),
            ),
            (Some(workspace_code), None) => (
                "SELECT workspace_code, agent_code, tool_code, created_at, updated_at
                 FROM workspace_internal_agent_tool_assignments
                WHERE workspace_code = ?1
                ORDER BY agent_code ASC, tool_code ASC",
                Some(vec![workspace_code]),
            ),
            (None, Some(agent_code)) => (
                "SELECT workspace_code, agent_code, tool_code, created_at, updated_at
                 FROM workspace_internal_agent_tool_assignments
                WHERE agent_code = ?1
                ORDER BY workspace_code ASC, agent_code ASC, tool_code ASC",
                Some(vec![agent_code]),
            ),
            (None, None) => (
                "SELECT workspace_code, agent_code, tool_code, created_at, updated_at
                 FROM workspace_internal_agent_tool_assignments
                ORDER BY workspace_code ASC, agent_code ASC, tool_code ASC",
                None,
            ),
        };
        let mut statement = self.connection.prepare(sql).map_err(storage_error)?;
        let map_row = |row: &rusqlite::Row<'_>| {
            Ok(WorkspaceInternalAgentToolAssignment {
                workspace_code: row.get(0)?,
                agent_code: row.get(1)?,
                tool_code: row.get(2)?,
                created_at: timestamp_from_millis(row.get(3)?),
                updated_at: timestamp_from_millis(row.get(4)?),
            })
        };
        let rows = if let Some(args) = arguments {
            statement.query_map(params_from_iter(args), map_row)
        } else {
            statement.query_map(params![], map_row)
        };
        let rows = rows.map_err(storage_error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(storage_error)
    }

    fn upsert_workspace_internal_agent_tool_assignment(
        &mut self,
        assignment: &WorkspaceInternalAgentToolAssignment,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "INSERT INTO workspace_internal_agent_tool_assignments (
                    workspace_code,
                    agent_code,
                    tool_code,
                    created_at,
                    updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(workspace_code, agent_code, tool_code) DO UPDATE SET
                    updated_at = excluded.updated_at",
                params![
                    assignment.workspace_code,
                    assignment.agent_code,
                    assignment.tool_code,
                    timestamp_to_millis(&assignment.created_at),
                    timestamp_to_millis(&assignment.updated_at),
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    fn delete_workspace_internal_agent_tool_assignments(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "DELETE FROM workspace_internal_agent_tool_assignments
                 WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    fn list_workspace_internal_agent_mcp_server_assignments(
        &mut self,
        workspace_code: Option<&str>,
        agent_code: Option<&str>,
    ) -> Result<Vec<WorkspaceInternalAgentMcpServerAssignment>, AgentManagementError> {
        let (sql, arguments): (&str, Option<Vec<&str>>) = match (workspace_code, agent_code) {
            (Some(workspace_code), Some(agent_code)) => (
                "SELECT workspace_code, agent_code, server_code, created_at, updated_at
                 FROM workspace_internal_agent_mcp_server_assignments
                 WHERE workspace_code = ?1 AND agent_code = ?2
                 ORDER BY server_code ASC",
                Some(vec![workspace_code, agent_code]),
            ),
            (Some(workspace_code), None) => (
                "SELECT workspace_code, agent_code, server_code, created_at, updated_at
                 FROM workspace_internal_agent_mcp_server_assignments
                 WHERE workspace_code = ?1
                 ORDER BY agent_code ASC, server_code ASC",
                Some(vec![workspace_code]),
            ),
            (None, Some(agent_code)) => (
                "SELECT workspace_code, agent_code, server_code, created_at, updated_at
                 FROM workspace_internal_agent_mcp_server_assignments
                 WHERE agent_code = ?1
                 ORDER BY workspace_code ASC, agent_code ASC, server_code ASC",
                Some(vec![agent_code]),
            ),
            (None, None) => (
                "SELECT workspace_code, agent_code, server_code, created_at, updated_at
                 FROM workspace_internal_agent_mcp_server_assignments
                 ORDER BY workspace_code ASC, agent_code ASC, server_code ASC",
                None,
            ),
        };
        let mut statement = self.connection.prepare(sql).map_err(storage_error)?;
        let map_row = |row: &rusqlite::Row<'_>| {
            Ok(WorkspaceInternalAgentMcpServerAssignment {
                workspace_code: row.get(0)?,
                agent_code: row.get(1)?,
                server_code: row.get(2)?,
                created_at: timestamp_from_millis(row.get(3)?),
                updated_at: timestamp_from_millis(row.get(4)?),
            })
        };
        let rows = if let Some(args) = arguments {
            statement.query_map(params_from_iter(args), map_row)
        } else {
            statement.query_map(params![], map_row)
        };
        rows.map_err(storage_error)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(storage_error)
    }

    fn upsert_workspace_internal_agent_mcp_server_assignment(
        &mut self,
        assignment: &WorkspaceInternalAgentMcpServerAssignment,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "INSERT INTO workspace_internal_agent_mcp_server_assignments (
                    workspace_code,
                    agent_code,
                    server_code,
                    created_at,
                    updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(workspace_code, agent_code, server_code) DO UPDATE SET
                    updated_at = excluded.updated_at",
                params![
                    assignment.workspace_code,
                    assignment.agent_code,
                    assignment.server_code,
                    timestamp_to_millis(&assignment.created_at),
                    timestamp_to_millis(&assignment.updated_at),
                ],
            )
            .map_err(storage_error)?;
        Ok(())
    }

    fn delete_workspace_internal_agent_mcp_server_assignments(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<(), AgentManagementError> {
        self.connection
            .execute(
                "DELETE FROM workspace_internal_agent_mcp_server_assignments
                 WHERE workspace_code = ?1 AND agent_code = ?2",
                params![workspace_code, agent_code],
            )
            .map_err(storage_error)?;
        Ok(())
    }
}

impl AgentManagementRepository for SqliteAgentManagementRepository {
    fn copy_initial_agent_skills(
        &mut self,
        from: &str,
        to: &str,
    ) -> Result<(), AgentManagementError> {
        let (from, to) = (from.to_owned(), to.to_owned());
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .copy_initial_agent_skills(&from, &to)
            },
            || AgentManagementError::StorageFailure,
        )
    }

    fn list_assistant_codes(&mut self) -> Result<Vec<String>, AgentManagementError> {
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.list_assistant_codes()
            },
            || AgentManagementError::StorageFailure,
        )
    }

    fn replace_workspace_resource_assignments(
        &mut self,
        policy: &WorkspaceInternalAgentPolicy,
        mcp: bool,
        codes: &[String],
    ) -> Result<(), AgentManagementError> {
        let policy = policy.clone();
        let codes = codes.to_vec();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .replace_workspace_resource_assignments(&policy, mcp, &codes)
            },
            || AgentManagementError::StorageFailure,
        )
    }

    fn list_internal_agent_groups(
        &mut self,
        scope: &str,
    ) -> Result<Vec<String>, AgentManagementError> {
        let scope = scope.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.list_internal_agent_groups(&scope)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_internal_agent_group(
        &mut self,
        scope: &str,
        name: &str,
    ) -> Result<bool, AgentManagementError> {
        let scope = scope.to_owned();
        let name = name.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_internal_agent_group(&scope, &name)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn save_internal_agent_group(
        &mut self,
        scope: &str,
        name: &str,
    ) -> Result<(), AgentManagementError> {
        let scope = scope.to_owned();
        let name = name.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .save_internal_agent_group(&scope, &name)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }

    fn list_tool_permissions(
        &mut self,
    ) -> Result<Vec<tron_harness_capability::ToolPermissionSetting>, AgentManagementError> {
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.list_tool_permissions()
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn replace_tool_permissions(
        &mut self,
        settings: &[tron_harness_capability::ToolPermissionSetting],
    ) -> Result<(), AgentManagementError> {
        let settings = settings.to_vec();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .replace_tool_permissions(&settings)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn native_tool_config(&mut self) -> Result<Option<String>, AgentManagementError> {
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.native_tool_config()
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn replace_native_tool_config(
        &mut self,
        config_json: &str,
    ) -> Result<(), AgentManagementError> {
        let config_json = config_json.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .replace_native_tool_config(&config_json)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_discovered_tools(
        &mut self,
    ) -> Result<Vec<crate::domain::agent::ToolCatalogRecord>, AgentManagementError> {
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.list_discovered_tools()
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn remember_discovered_tools(
        &mut self,
        tools: &[crate::domain::agent::ToolCatalogRecord],
    ) -> Result<(), AgentManagementError> {
        let tools = tools.to_vec();
        self.connection.call(
            move |connection| {
                let tx = super::framework_storage::business_transaction(
                    connection,
                    rusqlite::TransactionBehavior::Immediate,
                )
                .map_err(storage_error)?;
                {
                    // Parameterized batch upsert; unchanged rows are left alone.
                    let mut statement = tx.prepare(
                        "INSERT INTO platform_discovered_tools(tool_code,config_json) VALUES (?1,?2)
                         ON CONFLICT(tool_code) DO UPDATE SET config_json=excluded.config_json
                         WHERE config_json<>excluded.config_json",
                    ).map_err(storage_error)?;
                    for tool in &tools {
                        let json = serde_json::to_string(tool)
                            .map_err(|_| AgentManagementError::StorageFailure)?;
                        statement
                            .execute(params![tool.tool_code, json])
                            .map_err(storage_error)?;
                    }
                }
                tx.commit().map_err(storage_error)?;
                Ok(())
            },
            || AgentManagementError::StorageFailure,
        )
    }
    fn forget_discovered_tools(
        &mut self,
        tool_codes: &[String],
    ) -> Result<(), AgentManagementError> {
        let tool_codes = tool_codes.to_vec();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .forget_discovered_tools(&tool_codes)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn forget_tool_permissions(
        &mut self,
        tool_codes: &[String],
    ) -> Result<(), AgentManagementError> {
        let tool_codes = tool_codes.to_vec();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .forget_tool_permissions(&tool_codes)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn remember_discovered_tool(
        &mut self,
        tool: &crate::domain::agent::ToolCatalogRecord,
    ) -> Result<(), AgentManagementError> {
        let tool = tool.clone();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.remember_discovered_tool(&tool)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }

    fn agent_workspace_grants(
        &mut self,
        agent: &str,
    ) -> Result<Option<Vec<String>>, AgentManagementError> {
        let agent = agent.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.agent_workspace_grants(&agent)
            },
            || AgentManagementError::StorageFailure,
        )
    }
    fn assigned_agent_codes(
        &mut self,
        workspace: &str,
        agents: &[String],
    ) -> Result<Vec<String>, AgentManagementError> {
        let workspace = workspace.to_owned();
        let agents = agents.to_owned();
        self.connection.call_read(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .assigned_agent_codes(&workspace, &agents)
            },
            || AgentManagementError::StorageFailure,
        )
    }

    fn replace_agent_workspace_grants(
        &mut self,
        agent: &str,
        workspaces: &[String],
    ) -> Result<(), AgentManagementError> {
        let (agent, workspaces) = (agent.to_owned(), workspaces.to_vec());
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .replace_agent_workspace_grants(&agent, &workspaces)
            },
            || AgentManagementError::StorageFailure,
        )
    }

    fn insert_platform_internal_agent_config(
        &mut self,
        config: &PlatformInternalAgentConfig,
    ) -> Result<(), AgentManagementError> {
        let config = config.clone();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .insert_platform_internal_agent_config(&config)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }

    fn insert_workspace_internal_agent_definition(
        &mut self,
        definition: &WorkspaceInternalAgentDefinition,
    ) -> Result<(), AgentManagementError> {
        let definition = definition.clone();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .insert_workspace_internal_agent_definition(&definition)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }

    fn list_platform_internal_agent_configs(
        &mut self,
    ) -> Result<Vec<PlatformInternalAgentConfig>, AgentManagementError> {
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .list_platform_internal_agent_configs()
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn upsert_platform_internal_agent_config(
        &mut self,
        config: &PlatformInternalAgentConfig,
    ) -> Result<(), AgentManagementError> {
        let config = config.clone();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .upsert_platform_internal_agent_config(&config)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_platform_internal_agent_config(
        &mut self,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let agent_code = agent_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_platform_internal_agent_config(&agent_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_workspace_internal_agent(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let workspace_code = workspace_code.to_owned();
        let agent_code = agent_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_workspace_internal_agent(&workspace_code, &agent_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_workspace_internal_agent_definition(
        &mut self,
        workspace: &str,
        agent: &str,
    ) -> Result<(), AgentManagementError> {
        let workspace = workspace.to_owned();
        let agent = agent.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_workspace_internal_agent_definition(&workspace, &agent)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_workspace_internal_agent_definitions(
        &mut self,
        workspace_code: &str,
    ) -> Result<Vec<WorkspaceInternalAgentDefinition>, AgentManagementError> {
        let workspace_code = workspace_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .list_workspace_internal_agent_definitions(&workspace_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }

    fn list_workspace_internal_agent_definitions_batch(
        &mut self,
        workspaces: &[String],
    ) -> Result<Vec<WorkspaceInternalAgentDefinition>, AgentManagementError> {
        let workspaces = workspaces.to_vec();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .list_workspace_internal_agent_definitions_batch(&workspaces)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }

    fn upsert_workspace_internal_agent_definition(
        &mut self,
        definition: &WorkspaceInternalAgentDefinition,
    ) -> Result<(), AgentManagementError> {
        let definition = definition.clone();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .upsert_workspace_internal_agent_definition(&definition)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_system_agents(
        &mut self,
    ) -> Result<Vec<SystemAgentRegistryEntry>, AgentManagementError> {
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.list_system_agents()
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn upsert_system_agent(
        &mut self,
        agent: &SystemAgentRegistryEntry,
    ) -> Result<(), AgentManagementError> {
        let agent = agent.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.upsert_system_agent(&agent)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn insert_system_agent(
        &mut self,
        agent: &SystemAgentRegistryEntry,
    ) -> Result<(), AgentManagementError> {
        let agent = agent.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.insert_system_agent(&agent)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_system_agent(&mut self, agent_code: &str) -> Result<bool, AgentManagementError> {
        let agent_code = agent_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }.delete_system_agent(&agent_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn get_system_agent_model_cache(
        &mut self,
        agent_code: &str,
        config_identity: &str,
    ) -> Result<Option<SystemAgentModelCacheRecord>, AgentManagementError> {
        let agent_code = agent_code.to_owned();
        let config_identity = config_identity.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .get_system_agent_model_cache(&agent_code, &config_identity)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn upsert_system_agent_model_cache(
        &mut self,
        record: &SystemAgentModelCacheRecord,
    ) -> Result<(), AgentManagementError> {
        let record = record.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .upsert_system_agent_model_cache(&record)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn find_system_agent_cli_version_by_signature(
        &mut self,
        agent_code: &str,
        binary_signature: &str,
    ) -> Result<Option<String>, AgentManagementError> {
        let agent_code = agent_code.to_owned();
        let binary_signature = binary_signature.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .find_system_agent_cli_version_by_signature(&agent_code, &binary_signature)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn find_system_agent_config_by_external_identity(
        &mut self,
        agent_code: &str,
        external_cache_identity: &str,
    ) -> Result<Option<String>, AgentManagementError> {
        let agent_code = agent_code.to_owned();
        let external_cache_identity = external_cache_identity.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .find_system_agent_config_by_external_identity(
                        &agent_code,
                        &external_cache_identity,
                    )
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_workspace_system_policies(
        &mut self,
        workspace_code: Option<&str>,
    ) -> Result<Vec<WorkspaceSystemAgentPolicy>, AgentManagementError> {
        let workspace_code = workspace_code.map(ToOwned::to_owned);
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .list_workspace_system_policies(workspace_code.as_deref())
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn upsert_workspace_system_policy(
        &mut self,
        policy: &WorkspaceSystemAgentPolicy,
    ) -> Result<(), AgentManagementError> {
        let policy = policy.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .upsert_workspace_system_policy(&policy)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_workspace_system_policy(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let workspace_code = workspace_code.to_owned();
        let agent_code = agent_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_workspace_system_policy(&workspace_code, &agent_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_workspace_internal_agent_policies(
        &mut self,
        workspace_code: Option<&str>,
    ) -> Result<Vec<WorkspaceInternalAgentPolicy>, AgentManagementError> {
        let workspace_code = workspace_code.map(ToOwned::to_owned);
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .list_workspace_internal_agent_policies(workspace_code.as_deref())
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn upsert_workspace_internal_agent_policy(
        &mut self,
        policy: &WorkspaceInternalAgentPolicy,
    ) -> Result<(), AgentManagementError> {
        let policy = policy.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .upsert_workspace_internal_agent_policy(&policy)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_workspace_internal_agent_policy(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<bool, AgentManagementError> {
        let workspace_code = workspace_code.to_owned();
        let agent_code = agent_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_workspace_internal_agent_policy(&workspace_code, &agent_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_workspace_internal_agent_tool_assignments(
        &mut self,
        workspace_code: Option<&str>,
        agent_code: Option<&str>,
    ) -> Result<Vec<WorkspaceInternalAgentToolAssignment>, AgentManagementError> {
        let workspace_code = workspace_code.map(ToOwned::to_owned);
        let agent_code = agent_code.map(ToOwned::to_owned);
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .list_workspace_internal_agent_tool_assignments(
                        workspace_code.as_deref(),
                        agent_code.as_deref(),
                    )
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn upsert_workspace_internal_agent_tool_assignment(
        &mut self,
        assignment: &WorkspaceInternalAgentToolAssignment,
    ) -> Result<(), AgentManagementError> {
        let assignment = assignment.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .upsert_workspace_internal_agent_tool_assignment(&assignment)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_workspace_internal_agent_tool_assignments(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<(), AgentManagementError> {
        let workspace_code = workspace_code.to_owned();
        let agent_code = agent_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_workspace_internal_agent_tool_assignments(&workspace_code, &agent_code)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn list_workspace_internal_agent_mcp_server_assignments(
        &mut self,
        workspace_code: Option<&str>,
        agent_code: Option<&str>,
    ) -> Result<Vec<WorkspaceInternalAgentMcpServerAssignment>, AgentManagementError> {
        let workspace_code = workspace_code.map(ToOwned::to_owned);
        let agent_code = agent_code.map(ToOwned::to_owned);
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .list_workspace_internal_agent_mcp_server_assignments(
                        workspace_code.as_deref(),
                        agent_code.as_deref(),
                    )
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn upsert_workspace_internal_agent_mcp_server_assignment(
        &mut self,
        assignment: &WorkspaceInternalAgentMcpServerAssignment,
    ) -> Result<(), AgentManagementError> {
        let assignment = assignment.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .upsert_workspace_internal_agent_mcp_server_assignment(&assignment)
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
    fn delete_workspace_internal_agent_mcp_server_assignments(
        &mut self,
        workspace_code: &str,
        agent_code: &str,
    ) -> Result<(), AgentManagementError> {
        let workspace_code = workspace_code.to_owned();
        let agent_code = agent_code.to_owned();
        self.connection.call(
            move |connection| {
                SqliteAgentManagementRepositorySql { connection }
                    .delete_workspace_internal_agent_mcp_server_assignments(
                        &workspace_code,
                        &agent_code,
                    )
            },
            || storage_error(rusqlite::Error::InvalidQuery),
        )
    }
}

fn delete_by_tool_codes(
    connection: &Connection,
    table: &str,
    tool_codes: &[String],
) -> Result<(), AgentManagementError> {
    if tool_codes.is_empty() {
        return Ok(());
    }
    let selected = InList::new(1, tool_codes.iter().map(String::as_str));
    connection
        .execute(
            &format!(
                "DELETE FROM {table} WHERE tool_code IN ({})",
                selected.placeholders()
            ),
            selected.params(),
        )
        .map_err(storage_error)?;
    Ok(())
}
