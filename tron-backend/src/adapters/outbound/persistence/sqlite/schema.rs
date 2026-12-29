//! Tron 数据库初始化。业务库与本地身份库共用同一份全量规范化建库脚本（`migrations/nightly.sql`），
//! 各自只执行所属区段。早期预览版不兼容历史数据库；唯一例外是 SQLite 无法用
//! `CREATE TABLE IF NOT EXISTS` 修正既有 `CHECK` 约束的 `capability_resource_ownership`
//! 表，见 [`migrate_capability_resource_ownership`]。
//!
//! 每次打开库都在单个 `Immediate` 事务内完成三步：
//! 1. 重跑幂等 DDL 区段（全部 `CREATE TABLE/INDEX IF NOT EXISTS`）；
//! 2. 确保本库的 `tron_schema_meta(scope)` 行存在；
//! 3. 仅当记录的种子版本低于 [`CURRENT_SEED_VERSION`] 时执行一次 `-- tron:seeds:start..end`
//!    种子区段并提升版本。用户删除或修改过的内置数据不会在重启后复活。
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::framework_storage::business_transaction;

const NIGHTLY_SCHEMA: &str = include_str!("../../../../../migrations/nightly.sql");
const PROFILE_SECTION: &str = "-- tron:profiles\n";
const SEEDS_START: &str = "-- tron:seeds:start\n";
const SEEDS_END: &str = "-- tron:seeds:end\n";

/// 业务库在 `tron_schema_meta` 中的 scope 键。
const BUSINESS_SCOPE: &str = "business";
/// 本地身份库在 `tron_schema_meta` 中的 scope 键。
const PROFILES_SCOPE: &str = "local-profiles";
/// 当前种子版本：种子区段新增或修改内置数据时提升，旧库会在下次打开时补跑一次种子。
const CURRENT_SEED_VERSION: i64 = 1;

/// 业务库：`-- tron:profiles` 之前的 DDL 区段（每次执行）与种子区段（按版本执行一次）。
pub(crate) fn initialize_business(connection: &Connection) -> rusqlite::Result<()> {
    let (business, _) = NIGHTLY_SCHEMA
        .split_once(PROFILE_SECTION)
        .expect("身份登记库 SQL 区段");
    let (head, rest) = business
        .split_once(SEEDS_START)
        .expect("内置种子区段起始标记");
    let (seeds, tail) = rest.split_once(SEEDS_END).expect("内置种子区段结束标记");
    // DDL 可能分布在种子区段前后，两段拼起来才是完整建库脚本。
    let ddl = format!("{head}{tail}");
    initialize(connection, &ddl, seeds, BUSINESS_SCOPE, true)
}

/// 本地身份库：`-- tron:profiles` 之后的区段（无种子，仍登记元数据行）。
pub(crate) fn initialize_profiles(connection: &Connection) -> rusqlite::Result<()> {
    let (_, profiles) = NIGHTLY_SCHEMA
        .split_once(PROFILE_SECTION)
        .expect("身份登记库 SQL 区段");
    initialize(connection, profiles, "", PROFILES_SCOPE, false)
}

/// `seed_sql` 为空的库只登记版本，不执行种子。
fn initialize(
    connection: &Connection,
    ddl: &str,
    seed_sql: &str,
    scope: &str,
    migrate_ownership: bool,
) -> rusqlite::Result<()> {
    let transaction = business_transaction(connection, TransactionBehavior::Immediate)?;
    transaction.execute_batch(ddl)?;
    if migrate_ownership {
        migrate_capability_resource_ownership(&transaction)?;
        migrate_navigation_domains(&transaction)?;
    }
    let now_ms = chrono::Utc::now().timestamp_millis();
    transaction.execute(
        "INSERT INTO tron_schema_meta (scope, version, seeded_at_ms) VALUES (?1, 0, ?2)
         ON CONFLICT(scope) DO NOTHING",
        params![scope, now_ms],
    )?;
    let version: i64 = transaction.query_row(
        "SELECT version FROM tron_schema_meta WHERE scope = ?1",
        [scope],
        |row| row.get(0),
    )?;
    if version < CURRENT_SEED_VERSION {
        if !seed_sql.trim().is_empty() {
            transaction.execute_batch(seed_sql)?;
        }
        transaction.execute(
            "UPDATE tron_schema_meta SET version = ?2, seeded_at_ms = ?3 WHERE scope = ?1",
            params![scope, CURRENT_SEED_VERSION, now_ms],
        )?;
    }
    transaction.commit()
}

/// Rebuild `capability_resource_ownership` when it was created by a release
/// whose `CHECK(resource_kind IN ('skill','tool','mcp'))` predates `'agent'`.
/// SQLite never alters an existing table's CHECK through `CREATE TABLE IF NOT
/// EXISTS`, so the first open after upgrading must copy the rows into a new
/// table. Runs inside the caller's `Immediate` transaction: either the whole
/// rebuild commits with the schema initialization or it rolls back intact.
fn migrate_capability_resource_ownership(connection: &Connection) -> rusqlite::Result<()> {
    let existing: Option<String> = connection
        .query_row(
            "SELECT sql FROM sqlite_master
             WHERE type = 'table' AND name = 'capability_resource_ownership'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    let Some(existing) = existing else {
        // The profiles database has no capability tables; nothing to migrate.
        return Ok(());
    };
    if existing.to_ascii_lowercase().contains("'agent'") {
        return Ok(());
    }
    connection.execute_batch(
        "ALTER TABLE capability_resource_ownership RENAME TO capability_resource_ownership_legacy;
         CREATE TABLE capability_resource_ownership (
             pack_id        TEXT NOT NULL,
             resource_kind  TEXT NOT NULL CHECK(resource_kind IN ('skill','tool','mcp','agent')),
             resource_code  TEXT NOT NULL,
             available      INTEGER NOT NULL DEFAULT 1,
             PRIMARY KEY(resource_kind, resource_code)
         );
         INSERT INTO capability_resource_ownership (pack_id, resource_kind, resource_code, available)
             SELECT pack_id, resource_kind, resource_code, available
             FROM capability_resource_ownership_legacy;
         DROP TABLE capability_resource_ownership_legacy;",
    )
}

/// Add the per-domain main-agent prompt columns introduced after older local
/// business databases were created (`CREATE TABLE IF NOT EXISTS` does not add
/// columns to an existing `navigation_domains` table).
fn migrate_navigation_domains(connection: &Connection) -> rusqlite::Result<()> {
    let mut statement = connection.prepare("PRAGMA table_info(navigation_domains)")?;
    let columns = statement
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    if columns.is_empty() {
        return Ok(());
    }
    if !columns.contains("main_agent_prompt_mode") {
        connection.execute(
            "ALTER TABLE navigation_domains ADD COLUMN main_agent_prompt_mode TEXT NOT NULL DEFAULT 'Inherit' CHECK (main_agent_prompt_mode IN ('Inherit', 'Append', 'Override'))",
            [],
        )?;
    }
    if !columns.contains("main_agent_prompt") {
        connection.execute(
            "ALTER TABLE navigation_domains ADD COLUMN main_agent_prompt TEXT NOT NULL DEFAULT ''",
            [],
        )?;
    }
    Ok(())
}
