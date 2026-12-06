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

-- tron:migration:0018_remove_apps
-- Remove the Apps feature: navigation menu entry/layout item, tool catalog records, and app tables.
WITH children AS (
    SELECT child.id,
           COALESCE((SELECT MAX(root.position) FROM navigation_menu_tree_items root
                     WHERE root.tree_id = child.tree_id AND root.parent_item_id IS NULL), -1)
             + ROW_NUMBER() OVER (PARTITION BY child.tree_id ORDER BY child.position, child.id) AS new_position
    FROM navigation_menu_tree_items child
    JOIN navigation_menu_tree_items parent ON parent.id = child.parent_item_id
    JOIN navigation_menus menu ON menu.id = parent.menu_id
    WHERE menu.menu_code = 'APPS'
)
UPDATE navigation_menu_tree_items
SET parent_item_id = NULL, position = (SELECT new_position FROM children WHERE children.id = navigation_menu_tree_items.id)
WHERE id IN (SELECT id FROM children);

DELETE FROM navigation_menu_tree_items
WHERE menu_id IN (SELECT id FROM navigation_menus WHERE menu_code = 'APPS');

DELETE FROM navigation_menu_translations
WHERE menu_id IN (SELECT id FROM navigation_menus WHERE menu_code = 'APPS');

DELETE FROM navigation_pack_ownership
WHERE kind = 'Menu' AND code = 'APPS';

DELETE FROM navigation_menus
WHERE menu_code = 'APPS';

DELETE FROM platform_discovered_tools
WHERE tool_code IN ('app.page', 'app.create', 'app.update', 'app.delete', 'app.restore')
   OR json_extract(config_json, '$.domainCode') = 'harness_app'
   OR json_extract(config_json, '$.toolName') IN ('app_page', 'app_create', 'app_update', 'app_delete', 'app_restore');

DELETE FROM workspace_internal_agent_tool_assignments
WHERE tool_code IN ('app.page', 'app.create', 'app.update', 'app.delete', 'app.restore');

DELETE FROM platform_tool_permissions
WHERE tool_code IN ('app.page', 'app.create', 'app.update', 'app.delete', 'app.restore');

UPDATE workspace_session_links
SET business_json = json_remove(business_json, '$.app_code', '$.appCode')
WHERE json_valid(business_json)
  AND (json_type(business_json, '$.app_code') IS NOT NULL
       OR json_type(business_json, '$.appCode') IS NOT NULL);

DROP TABLE IF EXISTS project_app_links;
DROP TABLE IF EXISTS task_app_links;
DROP TABLE IF EXISTS app_tags;
DROP TABLE IF EXISTS apps;

-- tron:migration:0019_navigation_menu_tree_pinned_top_count
-- Allow each navigation menu tree to pin the first N root items at the top of the sidebar.
ALTER TABLE navigation_menu_trees
    ADD COLUMN pinned_top_count INTEGER NOT NULL DEFAULT 0 CHECK (pinned_top_count >= 0);

UPDATE navigation_menu_trees
SET pinned_top_count = MIN(
    4,
    (SELECT COUNT(*) FROM navigation_menu_tree_items WHERE tree_id = navigation_menu_trees.id AND parent_item_id IS NULL)
)
WHERE tree_code = 'ADVANCED' AND pinned_top_count = 0;

-- tron:migration:0020_rename_file_management_to_resource_management
-- Rename built-in File Management menu label to Resource Management for both fresh and upgraded databases.
UPDATE navigation_menu_translations
SET label = '资源管理'
WHERE menu_id = 734510000000000018 AND locale = 'zh-CN' AND label = '文件管理';

UPDATE navigation_menu_translations
SET label = 'Resource Management'
WHERE menu_id = 734510000000000018 AND locale = 'en-US' AND label = 'File Management';

-- tron:migration:0021_resource_category_and_provenance
-- Add free-form logical category and provenance metadata (manual/agent/system, topic, workspace directory) to resource_files.
ALTER TABLE resource_files ADD COLUMN category TEXT NOT NULL DEFAULT '';
ALTER TABLE resource_files ADD COLUMN producer_kind TEXT NOT NULL DEFAULT '';
ALTER TABLE resource_files ADD COLUMN producer_user_code TEXT NULL;
ALTER TABLE resource_files ADD COLUMN producer_agent_code TEXT NULL;
ALTER TABLE resource_files ADD COLUMN producer_project_code TEXT NULL;
ALTER TABLE resource_files ADD COLUMN producer_directory_code TEXT NULL;

CREATE INDEX IF NOT EXISTS idx_resource_files_workspace_category
    ON resource_files (workspace_code, category);
