use super::framework_storage::SharedDatabase;
use super::in_lists::InList;
use crate::application::capability::{
    CapabilityResource, CapabilityResourceKind, CapabilityResourceRepository,
    category_owned_by_pack,
};
use crate::domain::computer_use;
use rusqlite::{Connection, params};
pub struct SqliteCapabilityRepository(SharedDatabase);
impl SqliteCapabilityRepository {
    pub fn connect(url: &str) -> Result<Self, String> {
        SharedDatabase::open(url)
            .map(Self)
            .map_err(|e| e.to_string())
    }
}
fn failure(e: rusqlite::Error) -> String {
    e.to_string()
}
fn parse_kind(column: usize, value: String) -> rusqlite::Result<CapabilityResourceKind> {
    CapabilityResourceKind::parse(&value).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("unknown capability resource kind `{value}`"),
            )),
        )
    })
}
fn resources(c: &Connection) -> Result<Vec<CapabilityResource>, String> {
    let mut q = c.prepare("SELECT pack_id,resource_kind,resource_code,available FROM capability_resource_ownership").map_err(failure)?;
    q.query_map([], |r| {
        Ok(CapabilityResource {
            pack_id: r.get(0)?,
            kind: parse_kind(1, r.get(1)?)?,
            code: r.get(2)?,
            available: r.get(3)?,
        })
    })
    .map_err(failure)?
    .collect::<Result<Vec<_>, _>>()
    .map_err(failure)
}
impl CapabilityResourceRepository for SqliteCapabilityRepository {
    fn list(&mut self) -> Result<Vec<CapabilityResource>, String> {
        self.0
            .call(|c| resources(c), || "capability storage unavailable".into())
    }
    fn register(&mut self, items: &[CapabilityResource]) -> Result<(), String> {
        let items = items.to_vec();
        self.0.call(move |c| {
            let tx=c.transaction().map_err(failure)?;
            let existing=resources(&tx)?;
            let controlled = items.iter().filter(|resource| computer_use::is_pack(&resource.pack_id)).cloned().collect::<Vec<_>>();
            for r in items {
                if existing.iter().any(|e| e.kind==r.kind && e.code==r.code && e.pack_id!=r.pack_id) { return Err(format!("resource {} conflicts with another capability pack",r.code)); }
                tx.execute("INSERT INTO capability_resource_ownership VALUES(?1,?2,?3,?4) ON CONFLICT(resource_kind,resource_code) DO UPDATE SET available=excluded.available",params![r.pack_id,r.kind.as_str(),r.code,r.available]).map_err(failure)?;
            }
            // Pack registration never backfills agent selections; only the
            // computer-use isolation guard still strips restricted resources.
            if !controlled.is_empty() { update_assignments(&tx, &controlled, true)?; }
            tx.commit().map_err(failure)
        },||"capability storage unavailable".into())
    }
    fn transition(&mut self, pack: &str, enabled: bool, _agents: &[String]) -> Result<(), String> {
        let pack = pack.to_owned();
        self.0.call(move |c| {
            let tx=c.transaction().map_err(failure)?;
            let owned=resources(&tx)?.into_iter().filter(|r|r.pack_id==pack).collect::<Vec<_>>();
            tx.execute("UPDATE capability_resource_ownership SET available=?2 WHERE pack_id=?1",params![pack,enabled]).map_err(failure)?;
            for r in &owned { if r.kind == CapabilityResourceKind::Mcp { tx.execute("UPDATE platform_mcp_servers SET enabled=?2 WHERE server_code=?1",params![r.code,enabled]).map_err(failure)?; } }
            // Enabling only publishes the pack's skills (and resources above);
            // agent grants are never backfilled. Disabling still clears stale
            // tool, MCP and skill grants from every agent.
            tx.execute("UPDATE registry_skills SET available=?2 WHERE provider_pack_id=?1",params![pack,enabled]).map_err(failure)?;
            if !enabled {
                update_assignments(&tx,&owned,false)?;
                tx.execute("UPDATE agent_skill_assignments SET enabled=0 WHERE skill_name IN (SELECT skill_name FROM registry_skills WHERE provider_pack_id=?1)",[&pack]).map_err(failure)?;
            }
            tx.commit().map_err(failure)
        },||"capability storage unavailable".into())
    }
    fn remove(&mut self, pack: &str) -> Result<(), String> {
        let pack = pack.to_owned();
        self.0.call(
            move |c| {
                let tx = c.transaction().map_err(failure)?;
                let owned = resources(&tx)?
                    .into_iter()
                    .filter(|r| r.pack_id == pack)
                    .collect::<Vec<_>>();
                update_assignments(&tx, &owned, false)?;
                for r in &owned {
                    match r.kind {
                        CapabilityResourceKind::Mcp => {
                            tx.execute(
                                "DELETE FROM workspace_mcp_server_policies WHERE server_code=?1",
                                [&r.code],
                            )
                            .map_err(failure)?;
                            tx.execute(
                                "DELETE FROM platform_mcp_servers WHERE server_code=?1",
                                [&r.code],
                            )
                            .map_err(failure)?;
                        }
                        CapabilityResourceKind::Tool => {
                            tx.execute(
                                "DELETE FROM platform_tool_permissions WHERE tool_code=?1",
                                [&r.code],
                            )
                            .map_err(failure)?;
                            tx.execute(
                                "DELETE FROM platform_discovered_tools WHERE tool_code=?1",
                                [&r.code],
                            )
                                .map_err(failure)?;
                        }
                        CapabilityResourceKind::Agent => {
                            // Pack agents are lifecycle-owned; drop the whole
                            // platform-agent record with its workspace and skill
                            // grants so a later reinstall never hits a conflict.
                            super::agent_management_repository::delete_platform_internal_agent_records(
                                &tx,
                                &r.code,
                            )
                            .map_err(failure)?;
                        }
                        // Skills are pruned from the skill registry by the
                        // skill contribution; only their ownership rows below
                        // are removed here.
                        CapabilityResourceKind::Skill => {}
                    }
                }
                tx.execute(
                    "DELETE FROM capability_resource_ownership WHERE pack_id=?1",
                    [pack],
                )
                .map_err(failure)?;
                tx.commit().map_err(failure)
            },
            || "capability storage unavailable".into(),
        )
    }
    fn retain_kind(
        &mut self,
        kind: CapabilityResourceKind,
        owners: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), String> {
        let owners = owners.clone();
        self.0.call(
            move |connection| {
                let tx = connection.transaction().map_err(failure)?;
                let kind = kind.as_str();
                if owners.is_empty() {
                    tx.execute(
                        "DELETE FROM capability_resource_ownership WHERE resource_kind=?1",
                        [&kind],
                    )
                    .map_err(failure)?;
                } else {
                    let placeholders = std::iter::repeat_n("?", owners.len())
                        .collect::<Vec<_>>()
                        .join(",");
                    let sql = format!(
                        "DELETE FROM capability_resource_ownership WHERE resource_kind=?1 AND resource_code NOT IN ({placeholders})"
                    );
                    let mut values = Vec::with_capacity(owners.len() + 1);
                    values.push(kind);
                    values.extend(owners.keys().map(String::as_str));
                    tx.execute(&sql, rusqlite::params_from_iter(values))
                        .map_err(failure)?;
                }
                for (code, pack) in &owners {
                    tx.execute(
                        "UPDATE capability_resource_ownership SET pack_id=?2 WHERE resource_kind=?1 AND resource_code=?3",
                        params![kind, pack, code],
                    )
                    .map_err(failure)?;
                }
                tx.commit().map_err(failure)
            },
            || "capability storage unavailable".into(),
        )
    }
}
/// Remove pack-owned tool and MCP selections from agent policies. Enabling a
/// pack never adds to those selections; this helper only cleans up when a pack
/// is disabled or removed, or, with `only_other_controllers`, enforces the
/// computer-use isolation rule for non-controller agents during registration.
fn update_assignments(
    c: &Connection,
    owned: &[CapabilityResource],
    only_other_controllers: bool,
) -> Result<(), String> {
    let controlled = owned
        .iter()
        .filter(|resource| computer_use::is_pack(&resource.pack_id))
        .map(|resource| resource.code.as_str())
        .collect::<std::collections::HashSet<_>>();
    if !controlled.is_empty() {
        deselect_category(c, computer_use::DOMAIN, &computer_use::CONTROLLERS)?;
    }
    let tools = owned
        .iter()
        .filter(|r| r.kind == CapabilityResourceKind::Tool)
        .map(|r| r.code.clone())
        .collect::<Vec<_>>();
    let mcp = owned
        .iter()
        .filter(|r| r.kind == CapabilityResourceKind::Mcp)
        .map(|r| r.code.clone())
        .collect::<Vec<_>>();
    // A pack's own dedicated agents are lifecycle-managed together with the
    // pack: disabling/removing must clear *other* agents' grants, but keeping
    // the pack agents' own bindings lets a later re-enable restore them
    // without inventing new user selections.
    let pack_owned_agents: std::collections::HashSet<&str> = if only_other_controllers {
        std::collections::HashSet::new()
    } else {
        owned
            .iter()
            .filter(|r| r.kind == CapabilityResourceKind::Agent)
            .map(|r| r.code.as_str())
            .collect()
    };
    let pack_ids: Vec<String> = owned
        .iter()
        .map(|r| r.pack_id.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut q = c
        .prepare("SELECT agent_code,config_json FROM platform_internal_agent_configs")
        .map_err(failure)?;
    let configs = q
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(failure)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(failure)?;
    drop(q);
    for (agent, json) in configs {
        if only_other_controllers && computer_use::allows(&agent) {
            continue;
        }
        if pack_owned_agents.contains(agent.as_str()) {
            continue;
        }
        let mut config: serde_json::Value =
            serde_json::from_str(&json).map_err(|e| e.to_string())?;
        for (key, codes) in [("selectedToolCodes", &tools), ("selectedServerCodes", &mcp)] {
            let values = config[key].as_array().cloned().unwrap_or_default();
            let values = values
                .into_iter()
                .filter(|v| !v.as_str().is_some_and(|v| codes.iter().any(|c| c == v)))
                .collect::<Vec<_>>();
            config[key] = serde_json::Value::Array(values);
        }
        if !controlled.is_empty() && !computer_use::allows(&agent) {
            if let Some(categories) = config["selectedCategoryCodes"].as_array_mut() {
                categories.retain(|category| category.as_str() != Some(computer_use::DOMAIN));
            }
        }
        if !pack_ids.is_empty() {
            if let Some(categories) = config["selectedCategoryCodes"].as_array_mut() {
                categories.retain(|category| {
                    category
                        .as_str()
                        .is_none_or(|code| {
                            !pack_ids
                                .iter()
                                .any(|pack_id| category_owned_by_pack(pack_id, code))
                        })
                });
            }
        }
        c.execute(
            "UPDATE platform_internal_agent_configs SET config_json=?2 WHERE agent_code=?1",
            params![agent, config.to_string()],
        )
        .map_err(failure)?;
    }
    for (table, column, codes) in [
        (
            "workspace_internal_agent_tool_assignments",
            "tool_code",
            &tools,
        ),
        (
            "workspace_internal_agent_mcp_server_assignments",
            "server_code",
            &mcp,
        ),
    ] {
        for code in codes {
            if only_other_controllers {
                c.execute(
                    &format!(
                        "DELETE FROM {table} WHERE {column}=?1 AND agent_code NOT IN (?2,?3)"
                    ),
                    params![code, computer_use::CONTROLLERS[0], computer_use::CONTROLLERS[1]],
                )
                .map_err(failure)?;
            } else if pack_owned_agents.is_empty() {
                c.execute(
                    &format!("DELETE FROM {table} WHERE {column}=?1"),
                    [code],
                )
                .map_err(failure)?;
            } else {
                let excluded = InList::new(2, pack_owned_agents.iter().copied());
                let placeholders = excluded.placeholders().to_owned();
                let mut values = vec![rusqlite::types::Value::Text(code.clone())];
                values.extend(excluded.into_values());
                c.execute(
                    &format!(
                        "DELETE FROM {table} WHERE {column}=?1 AND agent_code NOT IN ({})",
                        placeholders
                    ),
                    rusqlite::params_from_iter(values),
                )
                .map_err(failure)?;
            }
        }
    }
    if !pack_ids.is_empty() {
        let excluded: Vec<&str> = pack_owned_agents.iter().copied().collect();
        deselect_pack_categories(c, &pack_ids, &excluded)?;
    }
    Ok(())
}

/// Remove pack category selections from workspace policies of other agents.
fn deselect_pack_categories(
    c: &Connection,
    pack_ids: &[String],
    excluded_agents: &[&str],
) -> Result<(), String> {
    let (sql, values) = if excluded_agents.is_empty() {
        (
            "SELECT workspace_code, agent_code, selected_category_codes
             FROM workspace_internal_agent_policies"
                .to_string(),
            Vec::new(),
        )
    } else {
        let excluded = InList::new(1, excluded_agents.iter().copied());
        (
            format!(
                "SELECT workspace_code, agent_code, selected_category_codes
                 FROM workspace_internal_agent_policies WHERE agent_code NOT IN ({})",
                excluded.placeholders()
            ),
            excluded.into_values(),
        )
    };
    let policies = {
        let mut q = c.prepare(&sql).map_err(failure)?;
        q.query_map(rusqlite::params_from_iter(values), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(failure)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(failure)?
    };
    for (workspace_code, agent_code, codes) in policies {
        let mut selected: Vec<serde_json::Value> =
            serde_json::from_str(&codes).map_err(|e| e.to_string())?;
        let before = selected.len();
        selected.retain(|code| {
            code.as_str().is_none_or(|code| {
                !pack_ids
                    .iter()
                    .any(|pack_id| category_owned_by_pack(pack_id, code))
            })
        });
        if selected.len() == before {
            continue;
        }
        c.execute(
            "UPDATE workspace_internal_agent_policies SET selected_category_codes=?1
             WHERE workspace_code=?2 AND agent_code=?3",
            params![
                serde_json::to_string(&selected).map_err(|e| e.to_string())?,
                workspace_code,
                agent_code
            ],
        )
        .map_err(failure)?;
    }
    Ok(())
}

/// Removes `category` from `selected_category_codes` of every policy whose
/// agent is not in `agents`. The JSON array column is decoded, filtered and
/// written back in Rust; policies without the category stay untouched.
fn deselect_category(c: &Connection, category: &str, agents: &[&str]) -> Result<(), String> {
    let excluded = InList::new(1, agents.iter().copied());
    let policies = {
        let mut q = c
            .prepare(&format!(
                "SELECT workspace_code, agent_code, selected_category_codes
                 FROM workspace_internal_agent_policies WHERE agent_code NOT IN ({})",
                excluded.placeholders()
            ))
            .map_err(failure)?;
        q.query_map(excluded.params(), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(failure)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(failure)?
    };
    for (workspace_code, agent_code, codes) in policies {
        let mut selected: Vec<serde_json::Value> =
            serde_json::from_str(&codes).map_err(|e| e.to_string())?;
        let before = selected.len();
        selected.retain(|code| code.as_str() != Some(category));
        if selected.len() == before {
            continue;
        }
        c.execute(
            "UPDATE workspace_internal_agent_policies SET selected_category_codes=?1
             WHERE workspace_code=?2 AND agent_code=?3",
            params![
                serde_json::to_string(&selected).map_err(|e| e.to_string())?,
                workspace_code,
                agent_code
            ],
        )
        .map_err(failure)?;
    }
    Ok(())
}
