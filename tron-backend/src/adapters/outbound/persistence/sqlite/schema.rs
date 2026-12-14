//! Tron 全新数据库初始化。两个数据库共用 SQL 定义，各自只执行所属区段。
use rusqlite::{Connection, TransactionBehavior, params};

use super::framework_storage::business_transaction;

const INITIAL_SCHEMA: &str = include_str!("../../../../../migrations/0001_init.sql");
const PROFILE_SECTION: &str = "-- tron:profiles\n";
const BUSINESS_MIGRATIONS: &[&str] = &[
    include_str!("../../../../../migrations/0002_post_1_0_2.sql"),
    include_str!("../../../../../migrations/0010_task_execution_records.sql"),
    include_str!("../../../../../migrations/0011_automation_concurrency_mode.sql"),
    include_str!("../../../../../migrations/0012_1_1_2.sql"),
    include_str!("../../../../../migrations/0013_session_imports.sql"),
    include_str!("../../../../../migrations/0014_1_1_3.sql"),
    include_str!("../../../../../migrations/0015_1_1_4.sql"),
    include_str!("../../../../../migrations/0016_1_2_0.sql"),

];
const MIGRATION_SECTION: &str = "-- tron:migration:";

pub(crate) fn initialize_business(connection: &Connection) -> rusqlite::Result<()> {
    let (business, _) = INITIAL_SCHEMA
        .split_once(PROFILE_SECTION)
        .expect("身份登记库 SQL 区段");
    initialize(connection, "business", business)?;
    // Initialize additive module storage from the same schema source. No existing
    // navigation rows or user layouts are rebuilt or migrated.
    let packs = business
        .split_once("-- tron:navigation-packs:start\n")
        .expect("navigation pack schema")
        .1
        .split_once("-- tron:navigation-packs:end")
        .expect("navigation pack schema end")
        .0;
    let tx = business_transaction(connection, TransactionBehavior::Immediate)?;
    tx.execute_batch(packs)?;
    let shortcuts = business
        .split_once("-- tron:shortcut-defaults:start\n")
        .expect("shortcut defaults schema")
        .1
        .split_once("-- tron:shortcut-defaults:end")
        .expect("shortcut defaults schema end")
        .0;
    tx.execute_batch(shortcuts)?;
    tx.commit()
}

pub(crate) fn initialize_profiles(connection: &Connection) -> rusqlite::Result<()> {
    let (_, profiles) = current_schema();
    initialize(connection, "local-profiles", profiles)
}

fn current_schema() -> (&'static str, &'static str) {
    include_str!("../../../../../migrations/0017_1_2_0.sql")
        .split_once("-- tron:local-profiles")
        .expect("local profiles schema")
}

fn initialize(connection: &Connection, scope: &str, sql: &str) -> rusqlite::Result<()> {
    let transaction = business_transaction(connection, TransactionBehavior::Immediate)?;
    let has_marker: bool = transaction.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'tron_schema_initialized')",
        [], |row| row.get(0),
    )?;
    let initialized = has_marker
        && transaction.query_row(
            "SELECT EXISTS(SELECT 1 FROM tron_schema_initialized WHERE scope = ?1)",
            params![scope],
            |row| row.get::<_, bool>(0),
        )?;
    if !initialized {
        transaction.execute_batch(sql)?;
    }
    if scope == "business" {
        refresh_builtin_run_count_defaults(&transaction)?;
        apply_business_migrations(&transaction)?;
    }
    transaction.commit()
}

// Replace the old built-in defaults once. A later user-selected limit, including
// 100, must survive subsequent startups; custom agents and other limits stay put.
fn refresh_builtin_run_count_defaults(connection: &Connection) -> rusqlite::Result<()> {
    const MARKER: &str = "builtin-unlimited-run-counts";
    let initialized: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM tron_schema_initialized WHERE scope = ?1)",
        [MARKER],
        |row| row.get(0),
    )?;
    if initialized {
        return Ok(());
    }
    connection.execute_batch(
        "UPDATE platform_internal_agent_configs
         SET config_json = json_set(config_json,
             '$.maxSteps', CASE WHEN json_extract(config_json, '$.maxSteps') = 100
                 THEN 0 ELSE json_extract(config_json, '$.maxSteps') END,
             '$.maxToolCalls', CASE WHEN json_extract(config_json, '$.maxToolCalls') = 100
                 THEN 0 ELSE json_extract(config_json, '$.maxToolCalls') END)
         WHERE agent_code IN ('main-agent', 'explore-agent', 'prd-agent', 'main-assistant', 'memory-assistant')
           AND (json_extract(config_json, '$.maxSteps') = 100
             OR json_extract(config_json, '$.maxToolCalls') = 100);",
    )?;
    connection.execute(
        "INSERT INTO tron_schema_initialized (scope) VALUES (?1)",
        [MARKER],
    )?;
    Ok(())
}

// Apply each business migration once. The marker holds the migration file stem
// so a migration never runs twice, including on databases created from 0001.
fn apply_business_migrations(connection: &Connection) -> rusqlite::Result<()> {
    for migration in BUSINESS_MIGRATIONS.iter().copied().chain([current_schema().0]) {
        for section in migration.split(MIGRATION_SECTION).skip(1) {
            let (name, sql) = section.split_once('\n').expect("migration section name");
            let name = name.trim();
            let applied: bool = connection.query_row(
                "SELECT EXISTS(SELECT 1 FROM tron_schema_initialized WHERE scope = ?1)",
                [name],
                |row| row.get(0),
            )?;
            if applied {
                continue;
            }
            connection.execute_batch(sql)?;
            connection.execute(
                "INSERT INTO tron_schema_initialized (scope) VALUES (?1)",
                [name],
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_0015_cleans_discovered_and_assigned_command_exec_read() {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        initialize_business(&conn).expect("init fresh business schema");
        conn.execute_batch(
            "DELETE FROM tron_schema_initialized WHERE scope = '0015_remove_discovered_command_exec_read';
             INSERT INTO platform_discovered_tools (tool_code, config_json)
             VALUES ('bash.task_read', '{\"toolCode\":\"bash.task_read\",\"toolName\":\"command_exec_read\"}');
             INSERT INTO workspace_internal_agent_tool_assignments (workspace_code, agent_code, tool_code, created_at, updated_at)
             VALUES ('ws-1', 'explore-agent', 'bash.task_read', 1, 1);
             INSERT INTO platform_tool_permissions (tool_code, config_json)
             VALUES ('bash.task_read', '{\"toolCode\":\"bash.task_read\",\"permission\":\"Auto\"}');",
        )
        .expect("seed legacy rows");

        initialize_business(&conn).expect("re-run migrations");

        let discovered: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM platform_discovered_tools WHERE tool_code = 'bash.task_read'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let assigned: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM workspace_internal_agent_tool_assignments WHERE tool_code = 'bash.task_read'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let perms: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM platform_tool_permissions WHERE tool_code = 'bash.task_read'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!((discovered, assigned, perms), (0, 0, 0));
    }

    #[test]
    fn migration_1_1_2_creates_tables_and_records_all_sections() {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        initialize_business(&conn).expect("init business schema");
        for table in [
            "system_agent_model_caches",
            "context_snapshot_blobs",
            "platform_observability_settings",
        ] {
            let exists: i64 = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    [table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(exists, 1, "missing table {table}");
        }
        for scope in [
            "0012_system_agent_model_caches",
            "0013_context_snapshot_blobs",
            "0014_remove_command_exec_read",
            "0015_remove_discovered_command_exec_read",
            "0016_observability_settings",
        ] {
            let recorded: i64 = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM tron_schema_initialized WHERE scope = ?1)",
                    [scope],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(recorded, 1, "missing migration marker {scope}");
        }
    }
}
