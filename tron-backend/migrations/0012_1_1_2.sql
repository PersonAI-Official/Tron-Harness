-- Changes for 1.1.2 after 1.1.1. Section markers retain compatibility with development databases.

-- tron:migration:0012_system_agent_model_caches
-- Cache external CLI model catalogs per CLI agent and config identity.
CREATE TABLE IF NOT EXISTS system_agent_model_caches (
    agent_code TEXT NOT NULL,
    config_identity TEXT NOT NULL,
    models_json TEXT NOT NULL,
    cli_version TEXT,
    external_cache_identity TEXT,
    binary_signature TEXT,
    fetched_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (agent_code, config_identity)
);

-- tron:migration:0013_context_snapshot_blobs
-- Deduplicate short-term memory snapshot message and tool payloads per session.
CREATE TABLE IF NOT EXISTS context_snapshot_blobs (
    session_code TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    kind TEXT NOT NULL,
    encoding TEXT NOT NULL DEFAULT 'identity',
    payload BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (session_code, content_hash)
);

-- tron:migration:0014_remove_command_exec_read
-- Remove deprecated command_exec_read / bash.task_read entries from persisted tool tables.
DELETE FROM platform_tool_permissions
WHERE tool_code IN ('bash.task_read', 'system.command.task.read', 'command_exec_read');

UPDATE platform_native_tool_config
SET config_json = REPLACE(
    REPLACE(
        REPLACE(config_json, ',"command_exec_read"', ''),
        '"command_exec_read",',
        ''
    ),
    '"command_exec_read"',
    ''
)
WHERE id = 1 AND config_json LIKE '%command_exec_read%';

-- tron:migration:0015_remove_discovered_command_exec_read
-- Remove deprecated command_exec_read / bash.task_read entries from discovered and assigned tool tables.
DELETE FROM platform_discovered_tools
WHERE tool_code IN ('bash.task_read', 'system.command.task.read', 'command_exec_read')
   OR json_extract(config_json, '$.toolName') = 'command_exec_read';

DELETE FROM workspace_internal_agent_tool_assignments
WHERE tool_code IN ('bash.task_read', 'system.command.task.read', 'command_exec_read');

DELETE FROM platform_tool_permissions
WHERE tool_code IN ('bash.task_read', 'system.command.task.read', 'command_exec_read');

-- tron:migration:0016_observability_settings
-- Platform-wide telemetry reporting/collection toggles (default disabled)
-- and retention/disk budget limits enforced on tron.telemetry.sqlite3.
CREATE TABLE IF NOT EXISTS platform_observability_settings (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    config_json TEXT NOT NULL CHECK(json_valid(config_json)),
    updated_at  INTEGER NOT NULL
);

-- tron:migration:0017_assistant_heartbeat_check_states
-- Persist per-check heartbeat gate state (trigger dedup fingerprint and active error incident).
CREATE TABLE IF NOT EXISTS assistant_heartbeat_check_states (
    assistant_code               TEXT NOT NULL REFERENCES assistants(assistant_code) ON DELETE CASCADE,
    check_id                     TEXT NOT NULL,
    last_checked_at              INTEGER,
    last_outcome                 TEXT,
    last_duration_ms             INTEGER,
    last_summary                 TEXT,
    last_error                   TEXT,
    last_triggered_fingerprint   TEXT,
    last_error_fingerprint       TEXT,
    active_error_notification_id TEXT,
    consecutive_failures         INTEGER NOT NULL DEFAULT 0,
    updated_at                   INTEGER NOT NULL,
    PRIMARY KEY (assistant_code, check_id)
);
