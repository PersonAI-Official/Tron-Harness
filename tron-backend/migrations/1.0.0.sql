-- Tron 1.0.0 全量规范化建库脚本（面向全新安装，不迁移历史数据库，清空 ~/.tron 后从零创建）。
-- 约定：零物理外键（仅逻辑外键列 + 复合索引，级联由 Rust 事务内完成）；零 SQLite 私有方言
-- （无 JSON 函数、无表达式索引、无触发器、无数据库侧计算时间的默认值；插入统一用标准 upsert 语法）；
-- 时间戳一律由应用层写入毫秒整数。
-- 结构：
--   1. DDL 区段：全部 CREATE TABLE/INDEX IF NOT EXISTS，幂等，每次打开库时在同一 Immediate 事务内重跑；
--   2. `-- tron:seeds:start` .. `-- tron:seeds:end`：内置种子数据，仅在 tron_schema_meta.version
--      低于当前种子版本时执行一次（schema.rs），用户删除或修改的种子不会在重启后复活；
--   3. `-- tron:profiles` 之后：本地身份库区段（无种子）。
-- 运行时按业务库和本地身份库分别执行所属区段；Framework 自有表由 Framework 存储插件创建；
-- 本脚本不创建全文或向量索引，数据库只保存业务表与规范化标量列。

-- tron:business

-- Per-database seed bookkeeping: `scope` is `business` for the business database and
-- `local-profiles` for the identity registry. `version` is bumped whenever the seed
-- section below must run again; `seeded_at_ms` is written by the application.
CREATE TABLE IF NOT EXISTS tron_schema_meta (
    scope        TEXT PRIMARY KEY,
    version      INTEGER NOT NULL,
    seeded_at_ms INTEGER NOT NULL
);

-- Platform agents without workspace grants see every workspace; explicit grants
-- are stored per agent.
CREATE TABLE IF NOT EXISTS agent_workspace_grant_policies (
    agent_code TEXT PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS agent_workspace_grants (
    agent_code TEXT NOT NULL,
    workspace_code TEXT NOT NULL,
    PRIMARY KEY (agent_code, workspace_code)
);

-- Durable queue for capability operations that must wait until every internal
-- agent is idle. `operation` is one of `enable`, `disable` or `uninstall`;
-- `force` only records an explicit uninstall confirmation.
-- `sequence` is a process-wide Snowflake identity (ordering only), never a
-- database-generated value.
CREATE TABLE IF NOT EXISTS capability_queue_items (
    sequence                  INTEGER PRIMARY KEY,
    item_id                   TEXT NOT NULL UNIQUE,
    pack_id                   TEXT NOT NULL,
    pack_name                 TEXT NOT NULL,
    operation                 TEXT NOT NULL,
    force                     INTEGER NOT NULL DEFAULT 0,
    locale                    TEXT NOT NULL,
    created_at                INTEGER NOT NULL,
    release_id                TEXT,
    expected_installed_version TEXT,
    expected_sha256           TEXT
);

-- One pending operation per package and kind. Enable and disable may both wait
-- so a later explicit request still wins in submission order.
CREATE UNIQUE INDEX IF NOT EXISTS capability_queue_items_pending_target
    ON capability_queue_items(pack_id, operation);

CREATE TABLE IF NOT EXISTS capability_operation_log (
    sequence    INTEGER PRIMARY KEY,
    item_id     TEXT NOT NULL UNIQUE,
    pack_id     TEXT NOT NULL,
    pack_name   TEXT NOT NULL,
    operation   TEXT NOT NULL,
    force       INTEGER NOT NULL DEFAULT 0,
    succeeded   INTEGER NOT NULL,
    error       TEXT,
    error_code  TEXT,
    finished_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS capability_operation_log_finished
    ON capability_operation_log(sequence DESC);

CREATE TABLE IF NOT EXISTS capability_resource_ownership (
    pack_id        TEXT NOT NULL,
    resource_kind  TEXT NOT NULL CHECK(resource_kind IN ('skill','tool','mcp','agent')),
    resource_code  TEXT NOT NULL,
    available      INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY(resource_kind, resource_code)
);

CREATE TABLE IF NOT EXISTS agent_skill_assignments (
    agent_code  TEXT NOT NULL,
    skill_name  TEXT NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 1,
    PRIMARY KEY (agent_code, skill_name)
);

-- Platform-owned always-on agents (PersonAI). `record_json` is the read model;
-- the indexed scalar columns mirror the fields used by SQL filters.
CREATE TABLE IF NOT EXISTS assistants (
    assistant_code    TEXT PRIMARY KEY,
    record_json       TEXT NOT NULL,
    kind              TEXT NOT NULL DEFAULT 'Custom',
    enabled           INTEGER NOT NULL,
    heartbeat_minutes INTEGER NOT NULL CHECK(heartbeat_minutes>0),
    next_heartbeat_at INTEGER NOT NULL,
    is_main           INTEGER NOT NULL DEFAULT 0 CHECK(is_main IN (0,1))
);
CREATE UNIQUE INDEX IF NOT EXISTS assistants_single_main ON assistants(is_main) WHERE is_main=1;

-- Souls are platform identities; builtin seeds are inserted once by the seed section.
CREATE TABLE IF NOT EXISTS assistant_souls (
    assistant_code TEXT PRIMARY KEY,
    name           TEXT NOT NULL DEFAULT '',
    state          TEXT NOT NULL DEFAULT 'Uninitialized',
    record_json    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS assistant_sessions (
    session_code    TEXT PRIMARY KEY,
    assistant_code TEXT NOT NULL,
    purpose         TEXT NOT NULL,
    correlation_key TEXT NOT NULL,
    record_json     TEXT NOT NULL,
    UNIQUE(assistant_code, purpose, correlation_key)
);

CREATE TABLE IF NOT EXISTS assistant_events (
    event_id       TEXT PRIMARY KEY,
    assistant_code TEXT NOT NULL,
    dedup_key      TEXT NOT NULL UNIQUE,
    source         TEXT NOT NULL,
    session_code   TEXT,
    status         TEXT NOT NULL,
    available_at   INTEGER NOT NULL,
    lease_until    INTEGER,
    lease_token    TEXT,
    attempts       INTEGER NOT NULL DEFAULT 0,
    record_json    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS assistant_events_ready ON assistant_events(status, available_at, lease_until);
CREATE INDEX IF NOT EXISTS assistant_events_assistant ON assistant_events(assistant_code, source, status);
CREATE INDEX IF NOT EXISTS assistant_events_session ON assistant_events(session_code, status);

CREATE TABLE IF NOT EXISTS assistant_heartbeat_check_states (
    assistant_code               TEXT NOT NULL,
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

CREATE TABLE IF NOT EXISTS assistant_session_recovery_states (
    target_kind          TEXT NOT NULL,
    target_id            TEXT NOT NULL,
    assistant_code       TEXT NOT NULL,
    origin_failed_run_id TEXT NOT NULL,
    last_failed_run_id   TEXT NOT NULL,
    last_recovery_run_id TEXT,
    attempt_count        INTEGER NOT NULL DEFAULT 0,
    first_failed_at      INTEGER NOT NULL,
    last_attempt_at      INTEGER,
    next_retry_at        INTEGER,
    last_error           TEXT,
    exhausted_at         INTEGER,
    updated_at           INTEGER NOT NULL,
    PRIMARY KEY (target_kind, target_id)
);
CREATE INDEX IF NOT EXISTS assistant_session_recovery_assistant
    ON assistant_session_recovery_states(assistant_code, updated_at);

CREATE TABLE IF NOT EXISTS assistant_memory_batches (
    batch_code   TEXT PRIMARY KEY,
    user_code    TEXT NOT NULL,
    assistant_code TEXT NOT NULL,
    status       TEXT NOT NULL,
    record_json  TEXT NOT NULL,
    created_at   INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS assistant_memory_one_active
    ON assistant_memory_batches(user_code, assistant_code) WHERE status='Active';

CREATE TABLE IF NOT EXISTS assistant_memory_cursors (
    user_code       TEXT NOT NULL,
    assistant_code  TEXT NOT NULL,
    source_key      TEXT NOT NULL,
    source_version  TEXT NOT NULL,
    PRIMARY KEY(user_code, assistant_code, source_key)
);

CREATE TABLE IF NOT EXISTS assistant_skill_candidates (
    candidate_code TEXT PRIMARY KEY,
    user_code       TEXT NOT NULL,
    assistant_code  TEXT NOT NULL,
    batch_code      TEXT NOT NULL,
    skill_name      TEXT NOT NULL,
    record_json     TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    UNIQUE(batch_code, skill_name)
);
CREATE INDEX IF NOT EXISTS assistant_skill_candidates_user ON assistant_skill_candidates(user_code, created_at);

-- Durable business changes assessed by a PersonAI. `session_code`, `kind` and
-- `resolved_at` mirror the fields used by SQL filters.
CREATE TABLE IF NOT EXISTS assistant_work_changes (
    change_id     TEXT PRIMARY KEY,
    assistant_code TEXT NOT NULL,
    task_code     TEXT NOT NULL,
    change_key    TEXT NOT NULL,
    kind          TEXT NOT NULL DEFAULT 'Progress',
    session_code  TEXT,
    resolved_at   INTEGER,
    fingerprint   TEXT NOT NULL,
    record_json   TEXT NOT NULL,
    created_at    INTEGER NOT NULL,
    UNIQUE(assistant_code, task_code, change_key),
    UNIQUE(assistant_code, task_code, fingerprint)
);
CREATE INDEX IF NOT EXISTS idx_assistant_work_changes_task
    ON assistant_work_changes(assistant_code, task_code, created_at);
CREATE INDEX IF NOT EXISTS idx_assistant_work_changes_session
    ON assistant_work_changes(assistant_code, session_code, resolved_at);
CREATE INDEX IF NOT EXISTS idx_assistant_work_changes_open_session
    ON assistant_work_changes(session_code, resolved_at);

-- Durable delivery receipts. `assistant_code`, `target_session_code` and
-- `candidate_code` are extracted from the payload for scoping; `read_at` and
-- `archived_at` are updated in place by standard SQL.
CREATE TABLE IF NOT EXISTS platform_notifications (
    notification_id    TEXT PRIMARY KEY,
    dedup_key          TEXT NOT NULL UNIQUE,
    assistant_code     TEXT,
    target_session_code TEXT,
    candidate_code     TEXT,
    read_at            INTEGER,
    archived_at        INTEGER,
    record_json        TEXT NOT NULL,
    created_at         INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS platform_notifications_created ON platform_notifications(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_platform_notifications_assistant_created
    ON platform_notifications(assistant_code, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_platform_notifications_candidate ON platform_notifications(candidate_code);
CREATE INDEX IF NOT EXISTS idx_platform_notifications_target_session ON platform_notifications(target_session_code);
CREATE INDEX IF NOT EXISTS idx_platform_notifications_unarchived
    ON platform_notifications(created_at DESC) WHERE archived_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_platform_notifications_archived
    ON platform_notifications(archived_at) WHERE archived_at IS NOT NULL;

-- Collaboration threads. `status` (summary.status), `origin_session_code` and
-- `revision` are scalar columns; writers compare-and-swap on the revision.
CREATE TABLE IF NOT EXISTS collaboration_threads (
    session_id         TEXT PRIMARY KEY,
    workspace_code     TEXT NOT NULL,
    user_code          TEXT,
    owner_kind         TEXT NOT NULL,
    owner_code         TEXT NOT NULL,
    status             TEXT NOT NULL DEFAULT '',
    origin_session_code TEXT,
    revision           INTEGER NOT NULL DEFAULT 0,
    record_json        TEXT NOT NULL,
    updated_at         INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS collaboration_threads_owner
    ON collaboration_threads(owner_kind, owner_code, workspace_code);

CREATE TABLE IF NOT EXISTS collaboration_thread_feedback (
    event_key   TEXT PRIMARY KEY,
    session_id  TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    delivered   INTEGER NOT NULL DEFAULT 0,
    created_at  INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS collaboration_thread_feedback_pending
    ON collaboration_thread_feedback(delivered, created_at);

-- Platform internal agent definitions are stored in their final form; name
-- merging and defaults are a Rust concern (no triggers).
CREATE TABLE IF NOT EXISTS platform_internal_agent_configs (
    agent_code TEXT PRIMARY KEY,
    config_json TEXT NOT NULL
);

-- Global named native-exposure schemes. Agents select a scheme in their
-- workspace policy; absent selection inherits default_scheme_code from this row.
CREATE TABLE IF NOT EXISTS platform_native_tool_config (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    config_json TEXT NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS platform_discovered_tools (
    tool_code   TEXT PRIMARY KEY,
    config_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS platform_tool_permissions (
    tool_code   TEXT PRIMARY KEY,
    config_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS platform_mcp_gateway_configs (
    singleton_key            TEXT PRIMARY KEY,
    gateway_enabled          INTEGER NOT NULL,
    variables_endpoint_enabled INTEGER NOT NULL,
    created_at               INTEGER NOT NULL,
    updated_at               INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS platform_mcp_servers (
    server_code              TEXT PRIMARY KEY,
    name                     TEXT NOT NULL,
    description              TEXT,
    url                      TEXT NOT NULL,
    auth_kind                TEXT NOT NULL,
    auth_payload_json        TEXT,
    headers_json             TEXT,
    enabled                  INTEGER NOT NULL,
    last_health_status        TEXT NOT NULL CHECK (last_health_status IN ('never_checked', 'healthy', 'unhealthy')),
    last_health_message       TEXT,
    last_health_checked_at   INTEGER,
    created_at               INTEGER NOT NULL,
    updated_at               INTEGER NOT NULL,
    transport_kind           TEXT NOT NULL DEFAULT 'streamable_http',
    headers_variable_refs_json TEXT NOT NULL DEFAULT '{}',
    command                  TEXT NOT NULL DEFAULT '',
    args_json                TEXT NOT NULL DEFAULT '[]',
    env_variable_refs_json   TEXT NOT NULL DEFAULT '{}',
    env_passthrough_refs_json TEXT NOT NULL DEFAULT '[]',
    working_directory        TEXT,
    fallback_url             TEXT,
    elicitation_mode         TEXT NOT NULL DEFAULT 'auto' CHECK (elicitation_mode IN ('auto', 'disabled', 'fallback_on_headless')),
    skills_enabled           INTEGER NOT NULL DEFAULT 1 CHECK (skills_enabled IN (0, 1)),
    mcp_protocol_version     TEXT,
    discovered_skills_preview_json TEXT
);
CREATE INDEX IF NOT EXISTS idx_platform_mcp_servers_enabled_updated_at
    ON platform_mcp_servers (enabled, updated_at);

CREATE TABLE IF NOT EXISTS platform_variables (
    id              INTEGER PRIMARY KEY,
    variable_key    TEXT NOT NULL UNIQUE,
    variable_value  TEXT NOT NULL,
    description     TEXT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    is_sensitive    INTEGER NOT NULL DEFAULT 0,
    value_nonce     TEXT NULL,
    value_tag       TEXT NULL,
    value_algorithm TEXT NULL,
    value_key_version TEXT NULL
);
CREATE INDEX IF NOT EXISTS idx_platform_variables_variable_key
    ON platform_variables(variable_key);

-- Platform-wide telemetry reporting/collection toggles and retention/disk
-- budget limits enforced on telemetry.db.
CREATE TABLE IF NOT EXISTS platform_observability_settings (
    id          INTEGER PRIMARY KEY CHECK (id = 1),
    config_json TEXT NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS internal_agent_groups (
    scope_code TEXT NOT NULL,
    name       TEXT NOT NULL CHECK(length(name) BETWEEN 1 AND 60),
    PRIMARY KEY (scope_code, name)
);

CREATE TABLE IF NOT EXISTS system_agent_registries (
    fast_mode        INTEGER NOT NULL DEFAULT 0,
    reasoning_effort TEXT,
    avatar_id        TEXT,
    agent_code       TEXT PRIMARY KEY,
    base_agent_code  TEXT,
    model_id         TEXT,
    name             TEXT NOT NULL,
    description      TEXT NOT NULL,
    runtime_type     TEXT NOT NULL,
    command_name     TEXT NOT NULL,
    source           TEXT NOT NULL,
    enabled          INTEGER NOT NULL DEFAULT 1,
    available        INTEGER NOT NULL DEFAULT 0,
    last_scanned_at  INTEGER,
    last_seen_at     INTEGER,
    last_error       TEXT
);

-- Cache external CLI model catalogs per CLI agent and config identity.
CREATE TABLE IF NOT EXISTS system_agent_model_caches (
    agent_code             TEXT NOT NULL,
    config_identity       TEXT NOT NULL,
    models_json           TEXT NOT NULL,
    cli_version           TEXT,
    external_cache_identity TEXT,
    binary_signature      TEXT,
    fetched_at            INTEGER NOT NULL,
    updated_at            INTEGER NOT NULL,
    PRIMARY KEY (agent_code, config_identity)
);

CREATE TABLE IF NOT EXISTS workspace_internal_agent_definitions (
    workspace_code           TEXT NOT NULL,
    agent_code               TEXT NOT NULL,
    name                     TEXT,
    description               TEXT NULL CHECK (description IS NULL OR length(trim(description)) <= 200),
    role_prompt              TEXT,
    created_at               INTEGER NOT NULL,
    updated_at               INTEGER NOT NULL,
    avatar_id                TEXT,
    group_name               TEXT,
    candidate_model_codes_json TEXT NOT NULL DEFAULT 'null',
    PRIMARY KEY (workspace_code, agent_code)
);

CREATE TABLE IF NOT EXISTS workspace_internal_agent_mcp_server_assignments (
    workspace_code TEXT NOT NULL,
    agent_code     TEXT NOT NULL,
    server_code    TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY (workspace_code, agent_code, server_code)
);
CREATE INDEX IF NOT EXISTS idx_workspace_internal_agent_mcp_server_assignments_workspace
    ON workspace_internal_agent_mcp_server_assignments (workspace_code, agent_code);

CREATE TABLE IF NOT EXISTS workspace_internal_agent_policies (
    selected_category_codes TEXT NOT NULL DEFAULT '[]',
    workspace_code          TEXT NOT NULL,
    agent_code              TEXT NOT NULL,
    tool_assignment_mode    TEXT NOT NULL,
    created_at              INTEGER NOT NULL,
    updated_at              INTEGER NOT NULL,
    max_steps               INTEGER NOT NULL DEFAULT 0,
    max_tool_calls          INTEGER NOT NULL DEFAULT 0,
    max_parallel_tool_calls INTEGER NOT NULL DEFAULT 4,
    mcp_access_mode         TEXT NOT NULL DEFAULT 'DISABLED',
    overridden_fields       TEXT NOT NULL
        DEFAULT '["toolAssignmentMode","mcpAccessMode","maxSteps","maxToolCalls","maxParallelToolCalls","selectedToolCodes","selectedServerCodes"]',
    PRIMARY KEY (workspace_code, agent_code)
);
CREATE INDEX IF NOT EXISTS idx_workspace_internal_agent_policies_workspace_code
    ON workspace_internal_agent_policies (workspace_code);

CREATE TABLE IF NOT EXISTS workspace_internal_agent_tool_assignments (
    workspace_code TEXT NOT NULL,
    agent_code     TEXT NOT NULL,
    tool_code      TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY (workspace_code, agent_code, tool_code)
);
CREATE INDEX IF NOT EXISTS idx_workspace_internal_agent_tool_assignments_agent_code
    ON workspace_internal_agent_tool_assignments (agent_code);
CREATE INDEX IF NOT EXISTS idx_workspace_internal_agent_tool_assignments_workspace_code
    ON workspace_internal_agent_tool_assignments (workspace_code);

CREATE TABLE IF NOT EXISTS workspace_mcp_server_policies (
    workspace_code TEXT NOT NULL,
    server_code    TEXT NOT NULL,
    enabled        INTEGER NOT NULL,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY (workspace_code, server_code)
);
CREATE INDEX IF NOT EXISTS idx_workspace_mcp_server_policies_workspace_code
    ON workspace_mcp_server_policies (workspace_code);

CREATE TABLE IF NOT EXISTS workspace_system_agent_policies (
    workspace_code TEXT NOT NULL,
    agent_code     TEXT NOT NULL,
    enabled        INTEGER NOT NULL,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY (workspace_code, agent_code)
);
CREATE INDEX IF NOT EXISTS idx_workspace_system_agent_policies_workspace_code
    ON workspace_system_agent_policies (workspace_code);

CREATE TABLE IF NOT EXISTS workspaces (
    id                    INTEGER PRIMARY KEY,
    workspace_code        TEXT NOT NULL UNIQUE,
    name                  TEXT NOT NULL,
    description           TEXT NULL,
    parent_workspace_code TEXT NULL,
    status                TEXT NOT NULL CHECK (status IN ('active', 'archived')),
    created_at            INTEGER NOT NULL,
    updated_at            INTEGER NOT NULL,
    archived_at           INTEGER NULL
);
CREATE INDEX IF NOT EXISTS idx_workspaces_parent_workspace_code
    ON workspaces(parent_workspace_code);
CREATE INDEX IF NOT EXISTS idx_workspaces_status
    ON workspaces(status);

CREATE TABLE IF NOT EXISTS workspace_task_flows (
    workspace_code TEXT PRIMARY KEY,
    flow_code      TEXT NOT NULL,
    updated_at     INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS workspace_variables (
    id              INTEGER PRIMARY KEY,
    workspace_code  TEXT NOT NULL,
    variable_key    TEXT NOT NULL,
    variable_value  TEXT NOT NULL,
    description     TEXT NULL,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    is_sensitive    INTEGER NOT NULL DEFAULT 0,
    value_nonce     TEXT NULL,
    value_tag       TEXT NULL,
    value_algorithm TEXT NULL,
    value_key_version TEXT NULL,
    UNIQUE (workspace_code, variable_key)
);
CREATE INDEX IF NOT EXISTS idx_workspace_variables_variable_key
    ON workspace_variables(variable_key);
CREATE INDEX IF NOT EXISTS idx_workspace_variables_workspace_code
    ON workspace_variables(workspace_code);

-- Business projection of a workspace conversation (pure scalar columns; no
-- JSON payload). Timestamps are milliseconds supplied by the application.
CREATE TABLE IF NOT EXISTS workspace_session_links (
    session_id             TEXT PRIMARY KEY,
    link_id                INTEGER NOT NULL DEFAULT 0,
    workspace_code         TEXT NOT NULL,
    project_code           TEXT,
    directory_code         TEXT,
    working_directory_code TEXT,
    user_code              TEXT,
    task_code              TEXT,
    source_type            TEXT NOT NULL,
    source_code            TEXT,
    agent_code             TEXT,
    execution_mode         TEXT NOT NULL,
    plan_mode              INTEGER NOT NULL DEFAULT 0 CHECK (plan_mode IN (0, 1)),
    sort_order             INTEGER,
    created_at             INTEGER NOT NULL,
    updated_at             INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_workspace_session_links_workspace_sort
    ON workspace_session_links(workspace_code, sort_order);
CREATE INDEX IF NOT EXISTS idx_workspace_session_links_user_source
    ON workspace_session_links(user_code, source_code);

-- Persisted plan metadata for a chat session; the Markdown body lives under
-- <profile>/tron.workspaces/sessions/<user>/<session_id>/.tron/plan.md.
CREATE TABLE IF NOT EXISTS chat_session_plans (
    session_id          TEXT PRIMARY KEY,
    plan_id             TEXT NOT NULL,
    title               TEXT NOT NULL,
    summary             TEXT,
    status              TEXT NOT NULL CHECK (status IN ('DRAFT', 'APPROVED', 'SUPERSEDED')),
    revision            INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
    relative_path       TEXT NOT NULL,
    content_sha256      TEXT NOT NULL,
    byte_size           INTEGER NOT NULL DEFAULT 0 CHECK (byte_size >= 0),
    last_run_code       TEXT,
    approved_revision   INTEGER,
    approved_at         INTEGER,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS projects (
    id            INTEGER PRIMARY KEY CHECK (id > 0),
    project_code  TEXT NOT NULL UNIQUE,
    workspace_code TEXT NOT NULL,
    name          TEXT NOT NULL,
    status        TEXT NOT NULL CHECK (status IN ('ACTIVE', 'ARCHIVED')),
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    archived_at   INTEGER,
    sort_order    INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_projects_active_name
    ON projects(workspace_code, name) WHERE status = 'ACTIVE';
CREATE INDEX IF NOT EXISTS idx_projects_workspace_updated
    ON projects(workspace_code, status, updated_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_projects_workspace_sort
    ON projects(workspace_code, status, sort_order);

CREATE TABLE IF NOT EXISTS directories (
    directory_code  TEXT PRIMARY KEY,
    workspace_code  TEXT NOT NULL,
    execution_host  TEXT NOT NULL,
    canonical_path  TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    archived        INTEGER NOT NULL DEFAULT 0 CHECK (archived IN (0, 1)),
    sort_order      INTEGER NOT NULL DEFAULT 0,
    UNIQUE (workspace_code, execution_host, canonical_path)
);
CREATE INDEX IF NOT EXISTS idx_directories_workspace_sort
    ON directories(workspace_code, archived, sort_order);

CREATE TABLE IF NOT EXISTS topic_memos (
    project_code TEXT PRIMARY KEY,
    notes        TEXT NOT NULL DEFAULT '',
    revision     INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0)
);

CREATE TABLE IF NOT EXISTS topic_references (
    reference_code  TEXT PRIMARY KEY,
    project_code    TEXT NOT NULL,
    kind            TEXT NOT NULL CHECK (kind IN ('Directory', 'Repository', 'Resource', 'Task', 'Link')),
    target_code     TEXT NOT NULL,
    connection_code TEXT NOT NULL DEFAULT '',
    label           TEXT NOT NULL,
    url             TEXT,
    UNIQUE (project_code, kind, target_code, connection_code)
);

CREATE TABLE IF NOT EXISTS task_flows (
    flow_code  TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS task_flow_statuses (
    flow_code   TEXT NOT NULL,
    status_code TEXT NOT NULL,
    name        TEXT NOT NULL,
    position    INTEGER NOT NULL,
    required    INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1)),
    PRIMARY KEY (flow_code, status_code),
    UNIQUE (flow_code, position)
);
CREATE INDEX IF NOT EXISTS idx_task_flow_statuses_flow_position
    ON task_flow_statuses(flow_code, position);

CREATE TABLE IF NOT EXISTS tasks (
    id                  INTEGER PRIMARY KEY,
    task_code           TEXT NOT NULL UNIQUE,
    workspace_code      TEXT NULL,
    owner_assistant_code TEXT NULL,
    due_at              INTEGER NULL,
    timezone            TEXT NOT NULL DEFAULT 'Asia/Shanghai',
    planned_start_at    INTEGER NULL,
    next_followup_at    INTEGER NULL,
    work_session_code   TEXT NULL,
    schedule_version    INTEGER NOT NULL DEFAULT 0,
    parent_task_code    TEXT NULL,
    title               TEXT NOT NULL,
    description         TEXT NULL,
    execution_result    TEXT NULL,
    flow_code           TEXT NOT NULL,
    status              TEXT NOT NULL,
    previous_status     TEXT NULL,
    priority            TEXT NOT NULL CHECK (priority IN ('Low', 'Medium', 'High', 'Extra High')),
    task_type           TEXT NOT NULL CHECK (task_type IN ('General', 'Feature', 'Bug')),
    source_type          TEXT NOT NULL CHECK (source_type IN ('Internal', 'GitHub', 'GitLab')),
    source_url          TEXT NULL,
    agent_code          TEXT NOT NULL DEFAULT 'main-agent',
    model_code          TEXT NULL,
    progress_value      INTEGER NOT NULL DEFAULT 0 CHECK (progress_value >= 0 AND progress_value <= 100),
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL,
    archived_at         INTEGER NULL
);
CREATE INDEX IF NOT EXISTS idx_tasks_assistant_followup
    ON tasks(owner_assistant_code, next_followup_at)
    WHERE owner_assistant_code IS NOT NULL AND archived_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_tasks_parent_task_code ON tasks(parent_task_code);
CREATE INDEX IF NOT EXISTS idx_tasks_workspace_flow ON tasks(workspace_code, flow_code);
-- Supports count and ordered pagination without decoding or sorting every task.
CREATE INDEX IF NOT EXISTS idx_tasks_list_scope
    ON tasks(owner_assistant_code, workspace_code, task_code, archived_at);
CREATE INDEX IF NOT EXISTS idx_tasks_owner_list
    ON tasks(owner_assistant_code, task_code, archived_at);
CREATE INDEX IF NOT EXISTS idx_tasks_workspace_status ON tasks(workspace_code, status);

CREATE TABLE IF NOT EXISTS task_agent_links (
    id        INTEGER PRIMARY KEY,
    task_code TEXT NOT NULL,
    agent_code TEXT NOT NULL,
    linked_at INTEGER NOT NULL,
    UNIQUE (task_code, agent_code)
);
CREATE INDEX IF NOT EXISTS idx_task_agent_links_task_code ON task_agent_links(task_code);

-- Durable execution history for task runs.
CREATE TABLE IF NOT EXISTS task_execution_records (
    execution_code TEXT PRIMARY KEY,
    task_code      TEXT NOT NULL,
    session_code   TEXT NULL,
    status         TEXT NOT NULL CHECK (status IN ('Running', 'Success', 'Failed')),
    summary        TEXT NULL,
    started_at     INTEGER NOT NULL,
    finished_at    INTEGER NULL,
    created_at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_task_executions_task_started
    ON task_execution_records(task_code, started_at DESC, execution_code DESC);
CREATE INDEX IF NOT EXISTS idx_task_executions_session
    ON task_execution_records(session_code);

CREATE TABLE IF NOT EXISTS automations (
    id                    INTEGER PRIMARY KEY,
    automation_code       TEXT NOT NULL UNIQUE,
    workspace_code        TEXT NOT NULL,
    name                  TEXT NOT NULL,
    description           TEXT NULL,
    agent_code            TEXT NOT NULL DEFAULT 'main-agent',
    model_code            TEXT NULL,
    prompt_text           TEXT NOT NULL,
    cron_expression       TEXT NOT NULL,
    scheduler_expression  TEXT NOT NULL,
    timezone              TEXT NOT NULL DEFAULT 'Asia/Shanghai',
    status                TEXT NOT NULL CHECK (status IN ('Active', 'Paused', 'Archived')),
    previous_status       TEXT NULL CHECK (previous_status IS NULL OR previous_status IN ('Active', 'Paused')),
    last_execution_status TEXT NULL CHECK (last_execution_status IS NULL OR last_execution_status IN ('Pending', 'Running', 'Success', 'Failed', 'Canceled', 'Skipped')),
    last_execution_code   TEXT NULL,
    last_execution_summary TEXT NULL,
    last_started_at       INTEGER NULL,
    last_finished_at      INTEGER NULL,
    concurrency_mode      TEXT NOT NULL DEFAULT 'Serial' CHECK (concurrency_mode IN ('Serial', 'Parallel')),
    created_at            INTEGER NOT NULL,
    updated_at            INTEGER NOT NULL,
    archived_at           INTEGER NULL
);
CREATE INDEX IF NOT EXISTS idx_automations_workspace_status ON automations(workspace_code, status);
CREATE INDEX IF NOT EXISTS idx_automations_workspace_updated ON automations(workspace_code, updated_at);

CREATE TABLE IF NOT EXISTS automation_execution_records (
    id             INTEGER PRIMARY KEY,
    execution_code TEXT NOT NULL UNIQUE,
    automation_code TEXT NOT NULL,
    workspace_code TEXT NOT NULL,
    session_code   TEXT NULL,
    trigger_source TEXT NOT NULL CHECK (trigger_source IN ('Scheduler', 'Manual')),
    status         TEXT NOT NULL CHECK (status IN ('Pending', 'Running', 'Success', 'Failed', 'Canceled', 'Skipped')),
    summary        TEXT NULL,
    scheduled_at   INTEGER NULL,
    started_at     INTEGER NOT NULL,
    finished_at    INTEGER NULL,
    created_at     INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_automation_executions_automation_started
    ON automation_execution_records(automation_code, started_at DESC);
CREATE INDEX IF NOT EXISTS idx_automation_executions_session
    ON automation_execution_records(session_code);
CREATE INDEX IF NOT EXISTS idx_automation_executions_workspace_started
    ON automation_execution_records(workspace_code, started_at DESC);
CREATE UNIQUE INDEX IF NOT EXISTS idx_automation_scheduler_tick
    ON automation_execution_records(automation_code, trigger_source, scheduled_at)
    WHERE trigger_source = 'Scheduler' AND scheduled_at IS NOT NULL;

CREATE TABLE IF NOT EXISTS chat_session_auto_model_routes (
    workspace_code        TEXT NOT NULL,
    session_code          TEXT NOT NULL,
    agent_code            TEXT NOT NULL,
    selection_json        TEXT NOT NULL,
    model_code            TEXT NOT NULL,
    context_window_tokens INTEGER NOT NULL,
    updated_at            INTEGER NOT NULL,
    PRIMARY KEY (workspace_code, session_code, agent_code)
);
CREATE INDEX IF NOT EXISTS idx_chat_session_auto_model_routes_session
    ON chat_session_auto_model_routes(session_code);

CREATE TABLE IF NOT EXISTS default_model_selections (
    scope_key      TEXT NOT NULL,
    workspace_code TEXT,
    model_type     TEXT NOT NULL,
    selection_kind TEXT NOT NULL,
    provider_code  TEXT,
    model_code     TEXT,
    quality_type   TEXT,
    route_code     TEXT,
    created_at     INTEGER NOT NULL,
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY(scope_key, model_type)
);

-- Bounded short-term memory snapshots per session; message and tool payloads
-- are content-addressed through context_snapshot_blobs.
CREATE TABLE IF NOT EXISTS context_snapshots (
    id                    TEXT PRIMARY KEY,
    session_id            TEXT NOT NULL,
    run_id                TEXT,
    step_id               TEXT,
    budget_breakdown_json TEXT,
    payload_json          TEXT NOT NULL,
    created_at_ms         INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_context_snapshots_session_created
    ON context_snapshots(session_id, created_at_ms);

-- Deduplicate short-term memory snapshot message and tool payloads per session.
CREATE TABLE IF NOT EXISTS context_snapshot_blobs (
    session_code TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    kind         TEXT NOT NULL,
    encoding     TEXT NOT NULL DEFAULT 'identity',
    payload      BLOB NOT NULL,
    created_at   INTEGER NOT NULL,
    PRIMARY KEY (session_code, content_hash)
);

-- External session import tracking (idempotent dedup + provenance) and onboarding state.
CREATE TABLE IF NOT EXISTS external_session_imports (
    provider              TEXT NOT NULL CHECK (provider IN ('opencode', 'codex', 'dsh')),
    external_session_id   TEXT NOT NULL,
    tron_session_code     TEXT NOT NULL,
    external_workspace_key TEXT NULL,
    tron_workspace_code   TEXT NOT NULL,
    original_cwd          TEXT NULL,
    source_updated_at_ms  INTEGER NOT NULL,
    source_turn_count     INTEGER NOT NULL DEFAULT 0,
    imported_at_ms        INTEGER NOT NULL,
    PRIMARY KEY (provider, external_session_id)
);
CREATE INDEX IF NOT EXISTS idx_external_session_imports_tron_session
    ON external_session_imports(tron_session_code);

CREATE TABLE IF NOT EXISTS session_import_onboarding_states (
    user_code    TEXT PRIMARY KEY,
    status       TEXT NOT NULL CHECK (status IN ('COMPLETED', 'DISMISSED', 'AUTO_SKIPPED')),
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS person_ai_device_identity (
    singleton_id INTEGER PRIMARY KEY CHECK(singleton_id = 1),
    device_id    TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS provider_authorization_sessions (
    session_id      TEXT PRIMARY KEY,
    provider_code   TEXT NOT NULL,
    server_base_url TEXT NOT NULL,
    client_name     TEXT NOT NULL,
    login_url       TEXT NOT NULL,
    status          TEXT NOT NULL,
    expires_at      INTEGER,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_provider_authorization_sessions_provider_updated
    ON provider_authorization_sessions(provider_code, updated_at DESC);

CREATE TABLE IF NOT EXISTS provider_connections (
    provider_code           TEXT PRIMARY KEY,
    person_ai_user_id       TEXT,
    person_ai_username      TEXT,
    server_base_url         TEXT NOT NULL,
    status                  TEXT NOT NULL,
    credentials_encrypted   TEXT,
    authorized_at           INTEGER,
    authorization_expires_at INTEGER,
    last_sync_at            INTEGER,
    last_error              TEXT,
    created_at              INTEGER NOT NULL,
    updated_at              INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS configured_model_providers (
    provider_id        TEXT PRIMARY KEY,
    configuration_json TEXT NOT NULL,
    updated_at         INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS configured_provider_models (
    provider_id TEXT NOT NULL,
    model_code  TEXT NOT NULL UNIQUE,
    PRIMARY KEY (provider_id, model_code)
);

CREATE TABLE IF NOT EXISTS provider_catalog_models (
    tags_json               TEXT NOT NULL DEFAULT '[]',
    provider_code           TEXT NOT NULL,
    model_code              TEXT NOT NULL,
    model_name              TEXT NOT NULL,
    upstream_vendor_code    TEXT NOT NULL DEFAULT '',
    upstream_vendor_name    TEXT,
    context_window_tokens   INTEGER,
    protocols               TEXT NOT NULL DEFAULT '["ChatCompletions"]',
    quality_type            TEXT NOT NULL DEFAULT 'High',
    input_coefficient       REAL,
    cache_hit_coefficient   REAL,
    output_coefficient      REAL,
    status                  TEXT NOT NULL,
    first_seen_at           INTEGER NOT NULL,
    last_seen_at            INTEGER,
    updated_at              INTEGER NOT NULL,
    PRIMARY KEY(provider_code, model_code, upstream_vendor_code, quality_type)
);
CREATE INDEX IF NOT EXISTS idx_provider_catalog_models_provider_status
    ON provider_catalog_models(provider_code, status, model_name);

CREATE TABLE IF NOT EXISTS provider_multimedia_catalog_models (
    upstream_vendor_code   TEXT,
    upstream_vendor_name   TEXT,
    input_coefficient      REAL,
    cache_hit_coefficient  REAL,
    output_coefficient     REAL,
    dimension               INTEGER NULL CHECK (dimension IS NULL OR dimension > 0),
    tags_json               TEXT NOT NULL DEFAULT '[]',
    provider_code           TEXT NOT NULL,
    model_id                TEXT NOT NULL,
    model_code              TEXT NOT NULL,
    model_name              TEXT NOT NULL,
    media_type              INTEGER NOT NULL,
    status                  TEXT NOT NULL,
    first_seen_at           INTEGER NOT NULL,
    last_seen_at            INTEGER,
    updated_at              INTEGER NOT NULL,
    PRIMARY KEY(provider_code, model_id)
);
CREATE INDEX IF NOT EXISTS idx_provider_multimedia_catalog_models_provider_status
    ON provider_multimedia_catalog_models(provider_code, status, media_type, model_name);
CREATE INDEX IF NOT EXISTS idx_provider_multimedia_catalog_models_embedding_route
    ON provider_multimedia_catalog_models(provider_code, media_type, status, model_code, model_id);

CREATE TABLE IF NOT EXISTS provider_model_run_snapshots (
    run_code                   TEXT PRIMARY KEY,
    session_code               TEXT,
    workspace_code             TEXT NOT NULL,
    selection_kind             TEXT NOT NULL,
    provider_code              TEXT NOT NULL,
    requested_model_code       TEXT,
    quality_type               TEXT,
    route_code                 TEXT,
    resolved_model_code        TEXT,
    resolved_model_name         TEXT,
    resolved_upstream_vendor_code TEXT,
    resolved_upstream_vendor_name TEXT,
    created_at                 INTEGER NOT NULL,
    updated_at                 INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_provider_run_snapshots_session
    ON provider_model_run_snapshots(session_code);

CREATE TABLE IF NOT EXISTS provider_sync_runs (
    sync_run_code  TEXT PRIMARY KEY,
    provider_code  TEXT NOT NULL,
    status         TEXT NOT NULL,
    started_at     INTEGER NOT NULL,
    completed_at   INTEGER,
    model_count    INTEGER,
    error_summary  TEXT
);
CREATE INDEX IF NOT EXISTS idx_provider_sync_runs_provider_started
    ON provider_sync_runs(provider_code, started_at DESC);

-- Routing sources per automatic router kind; merged by the application.
CREATE TABLE IF NOT EXISTS automatic_router_sources (
    router_kind  TEXT PRIMARY KEY,
    sources_json TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS connector_connections (
    connection_code     TEXT PRIMARY KEY,
    workspace_code      TEXT NOT NULL,
    owner_user_code     TEXT NOT NULL,
    provider_id         TEXT NOT NULL,
    name                TEXT NOT NULL,
    endpoint            TEXT NOT NULL,
    encrypted_credential TEXT NOT NULL,
    UNIQUE (workspace_code, owner_user_code, name)
);

CREATE TABLE IF NOT EXISTS prompts (
    id               INTEGER PRIMARY KEY,
    prompt_code      TEXT NOT NULL UNIQUE,
    display_name     TEXT NOT NULL,
    category         TEXT NOT NULL CHECK (category IN ('SYSTEM', 'DEVELOPER', 'PERSONA', 'TOOL', 'TEMPLATE', 'ACTION', 'AGENT_ROLE')),
    prompt_body      TEXT NOT NULL,
    description      TEXT NULL,
    enabled          INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    version          INTEGER NOT NULL DEFAULT 1 CHECK (version > 0),
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    built_in         INTEGER NOT NULL DEFAULT 0 CHECK (built_in IN (0, 1)),
    runtime_required INTEGER NOT NULL DEFAULT 0 CHECK (runtime_required IN (0, 1)),
    catalog_key      TEXT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_prompts_catalog_key
    ON prompts(catalog_key) WHERE catalog_key IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS idx_prompts_display_name
    ON prompts(display_name);

CREATE TABLE IF NOT EXISTS prompt_parameters (
    prompt_code    TEXT NOT NULL,
    parameter_name TEXT NOT NULL,
    parameter_type TEXT NOT NULL DEFAULT 'STRING'
        CHECK (parameter_type IN ('STRING', 'NUMBER', 'BOOLEAN', 'JSON')),
    description    TEXT NOT NULL CHECK (length(trim(description)) BETWEEN 1 AND 200),
    position       INTEGER NOT NULL,
    PRIMARY KEY (prompt_code, parameter_name)
);
CREATE INDEX IF NOT EXISTS idx_prompt_parameters_prompt_position
    ON prompt_parameters(prompt_code, position);

CREATE TABLE IF NOT EXISTS prompt_variables (
    prompt_code        TEXT NOT NULL,
    variable_name      TEXT NOT NULL,
    variable_type      TEXT NOT NULL DEFAULT 'STRING'
        CHECK (variable_type IN ('STRING', 'NUMBER', 'BOOLEAN', 'JSON')),
    description        TEXT NOT NULL CHECK (length(trim(description)) BETWEEN 1 AND 200),
    position           INTEGER NOT NULL,
    source_kind        TEXT NOT NULL DEFAULT 'MANAGED' CHECK (source_kind IN ('MANAGED', 'RUNTIME')),
    managed_variable_key TEXT NULL,
    runtime_provider   TEXT NULL,
    PRIMARY KEY (prompt_code, variable_name)
);
CREATE INDEX IF NOT EXISTS idx_prompt_variables_prompt_position
    ON prompt_variables(prompt_code, position);

CREATE TABLE IF NOT EXISTS registry_skills (
    skill_name        TEXT PRIMARY KEY,
    provider_pack_id  TEXT,
    available         INTEGER NOT NULL DEFAULT 1,
    source_ref        TEXT NOT NULL,
    source_type       TEXT NOT NULL CHECK (source_type IN ('Marketplace', 'GitHub', 'Git', 'Url', 'Local', 'Manual', 'BuiltIn')),
    registry_path     TEXT NOT NULL,
    declared_version  TEXT NULL,
    compatibility     TEXT NULL,
    update_status      TEXT NOT NULL CHECK (update_status IN ('Unknown', 'UpToDate', 'UpdateAvailable', 'Manual', 'Error')),
    managed_by        TEXT NOT NULL CHECK (managed_by IN ('Cli', 'Manual', 'BuiltIn')),
    last_checked_at   INTEGER NULL,
    last_updated_at   INTEGER NULL,
    last_error        TEXT NULL,
    created_at        INTEGER NOT NULL,
    updated_at        INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_registry_skills_managed_by ON registry_skills(managed_by);
CREATE INDEX IF NOT EXISTS idx_registry_skills_source_type ON registry_skills(source_type);

CREATE TABLE IF NOT EXISTS resource_code_registry (
    workspace_code TEXT NOT NULL COLLATE BINARY,
    resource_code  TEXT NOT NULL COLLATE BINARY,
    kind           TEXT NOT NULL,
    PRIMARY KEY (workspace_code, resource_code)
);

CREATE TABLE IF NOT EXISTS resource_files (
    id                     INTEGER PRIMARY KEY,
    workspace_code         TEXT NOT NULL COLLATE BINARY,
    resource_code          TEXT NOT NULL COLLATE BINARY,
    kind                   TEXT NOT NULL CHECK (kind IN ('FILE', 'IMAGE', 'PDF')),
    name                   TEXT NOT NULL,
    description            TEXT NOT NULL DEFAULT '',
    file_name              TEXT NOT NULL,
    file_extension         TEXT NOT NULL DEFAULT '',
    byte_size              INTEGER NOT NULL CHECK (byte_size >= 0),
    storage_locator        TEXT NOT NULL COLLATE BINARY,
    allow_inheritance      INTEGER NOT NULL CHECK (allow_inheritance IN (0, 1)) DEFAULT 0,
    revision               INTEGER NOT NULL DEFAULT 0,
    created_at             INTEGER NOT NULL,
    updated_at             INTEGER NOT NULL,
    -- Free-form logical category and provenance metadata.
    category               TEXT NOT NULL DEFAULT '',
    producer_kind          TEXT NOT NULL DEFAULT '',
    producer_user_code     TEXT NULL,
    producer_agent_code    TEXT NULL,
    producer_project_code  TEXT NULL,
    producer_directory_code TEXT NULL,
    UNIQUE(workspace_code, resource_code)
);
CREATE INDEX IF NOT EXISTS idx_resource_files_workspace
    ON resource_files (workspace_code);
CREATE INDEX IF NOT EXISTS idx_resource_files_workspace_category
    ON resource_files (workspace_code, category);

CREATE TABLE IF NOT EXISTS resource_chat_session_attachments (
    id              INTEGER PRIMARY KEY,
    workspace_code  TEXT NOT NULL COLLATE BINARY,
    session_code    TEXT NOT NULL COLLATE BINARY,
    attachment_code TEXT NOT NULL COLLATE BINARY,
    file_name       TEXT NOT NULL,
    content_type    TEXT NOT NULL,
    byte_size       INTEGER NOT NULL CHECK (byte_size > 0),
    storage_locator TEXT NOT NULL COLLATE BINARY,
    created_at      INTEGER NOT NULL,
    UNIQUE(session_code, attachment_code)
);
CREATE INDEX IF NOT EXISTS idx_resource_chat_session_attachments_session
    ON resource_chat_session_attachments (session_code, created_at, id);
CREATE INDEX IF NOT EXISTS idx_resource_chat_session_attachments_workspace
    ON resource_chat_session_attachments (workspace_code);

-- Default navigation definitions and arrangement.
CREATE TABLE IF NOT EXISTS navigation_domains (
    id                     INTEGER PRIMARY KEY CHECK (id > 0),
    domain_code            TEXT NOT NULL UNIQUE,
    built_in               INTEGER NOT NULL DEFAULT 0 CHECK (built_in IN (0, 1)),
    enabled                INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    is_default             INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    position               INTEGER NOT NULL DEFAULT 0 CHECK (position >= 0),
    main_agent_prompt_mode TEXT NOT NULL DEFAULT 'Inherit' CHECK (main_agent_prompt_mode IN ('Inherit', 'Append', 'Override')),
    main_agent_prompt      TEXT NOT NULL DEFAULT '',
    created_at             TEXT NOT NULL,
    updated_at             TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS navigation_domain_translations (
    id          INTEGER PRIMARY KEY CHECK (id > 0),
    domain_id   INTEGER NOT NULL,
    locale      TEXT NOT NULL CHECK (locale IN ('zh-CN', 'en-US')),
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    UNIQUE(domain_id, locale)
);

CREATE TABLE IF NOT EXISTS navigation_menus (
    id               INTEGER PRIMARY KEY CHECK (id > 0),
    menu_code        TEXT NOT NULL UNIQUE,
    source           TEXT NOT NULL CHECK (source IN ('BuiltIn', 'Custom')),
    menu_type        TEXT NOT NULL CHECK (menu_type IN ('Group', 'Internal', 'ExternalLink', 'Widget', 'PackPage')),
    page_code         TEXT,
    url              TEXT,
    icon             TEXT,
    description_zh_cn TEXT NOT NULL DEFAULT '',
    description_en_us TEXT NOT NULL DEFAULT '',
    enabled          INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    CHECK (
        (menu_type = 'Group' AND page_code IS NULL AND url IS NULL)
        OR (menu_type IN ('Internal', 'PackPage') AND page_code IS NOT NULL AND url IS NULL)
        OR (menu_type = 'ExternalLink' AND page_code IS NULL AND url IS NOT NULL)
        OR (menu_type = 'Widget' AND page_code IS NOT NULL AND url IS NULL)
    )
);

CREATE TABLE IF NOT EXISTS navigation_menu_translations (
    id      INTEGER PRIMARY KEY CHECK (id > 0),
    menu_id INTEGER NOT NULL,
    locale  TEXT NOT NULL CHECK (locale IN ('zh-CN', 'en-US')),
    label   TEXT NOT NULL,
    UNIQUE(menu_id, locale)
);

-- Each domain tree can pin the first N root items at the top of the sidebar.
CREATE TABLE IF NOT EXISTS navigation_menu_trees (
    id              INTEGER PRIMARY KEY CHECK (id > 0),
    tree_code       TEXT NOT NULL UNIQUE,
    tree_type       TEXT NOT NULL CHECK (tree_type = 'Domain'),
    domain_id      INTEGER NOT NULL UNIQUE,
    built_in        INTEGER NOT NULL DEFAULT 0 CHECK (built_in IN (0, 1)),
    enabled         INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    pinned_top_count INTEGER NOT NULL DEFAULT 0 CHECK (pinned_top_count >= 0),
    created_at      TEXT NOT NULL,
    updated_at      TEXT NOT NULL
);

-- Layout hierarchy is validated and kept duplicate-free by the navigation
-- service inside its write transaction (no expression/functional index).
CREATE TABLE IF NOT EXISTS navigation_menu_tree_items (
    id              INTEGER PRIMARY KEY CHECK (id > 0),
    tree_id         INTEGER NOT NULL,
    menu_id         INTEGER NOT NULL,
    parent_item_id  INTEGER,
    position        INTEGER NOT NULL CHECK (position >= 0),
    child_display   TEXT NOT NULL DEFAULT 'Inline' CHECK (child_display IN ('Inline', 'Flyout')),
    UNIQUE(tree_id, menu_id)
);
CREATE INDEX IF NOT EXISTS idx_navigation_menu_tree_item_position
    ON navigation_menu_tree_items (tree_id, parent_item_id, position);
CREATE INDEX IF NOT EXISTS idx_navigation_menu_tree_items_menu
    ON navigation_menu_tree_items (menu_id);

CREATE TABLE IF NOT EXISTS navigation_menu_tree_translations (
    id          INTEGER PRIMARY KEY CHECK (id > 0),
    tree_id     INTEGER NOT NULL,
    locale      TEXT NOT NULL CHECK (locale IN ('zh-CN', 'en-US')),
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    UNIQUE(tree_id, locale)
);

-- Capability-pack contributions and ownership; `navigation_pack_ownership`
-- rows are removed together with their pack or with the owned resource.
CREATE TABLE IF NOT EXISTS navigation_pack_state (
    pack_id       TEXT PRIMARY KEY,
    enabled       INTEGER NOT NULL CHECK(enabled IN (0,1)),
    manifest_json TEXT NOT NULL,
    layouts_json  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS navigation_pack_ownership (
    pack_id TEXT NOT NULL,
    kind    TEXT NOT NULL CHECK(kind IN ('Domain','Menu')),
    code    TEXT NOT NULL,
    PRIMARY KEY(kind, code)
);

CREATE TABLE IF NOT EXISTS shell_shortcut_defaults (
    action   TEXT PRIMARY KEY,
    key      TEXT NOT NULL,
    mod_key  INTEGER NOT NULL CHECK(mod_key IN (0,1)),
    alt_key  INTEGER NOT NULL CHECK(alt_key IN (0,1)),
    shift_key INTEGER NOT NULL CHECK(shift_key IN (0,1))
);

-- Connected third-party accounts. `credentials_encrypted` holds opaque
-- VariableCipher ciphertext (AES-256-GCM, bound to workspace/owner/account code);
-- one provider identity per owner, workspace and account kind. The first
-- account of a kind becomes the default; the default flag is maintained by
-- the application inside one write transaction.
CREATE TABLE IF NOT EXISTS external_accounts (
    account_code         TEXT PRIMARY KEY,
    workspace_code       TEXT NOT NULL,
    owner_user_code      TEXT NOT NULL,
    account_kind         TEXT NOT NULL,
    provider_id          TEXT NOT NULL,
    external_subject     TEXT NOT NULL,
    display_label        TEXT NOT NULL,
    is_default           INTEGER NOT NULL DEFAULT 0 CHECK(is_default IN (0,1)),
    status               TEXT NOT NULL CHECK(status IN ('CONNECTED', 'AUTH_REQUIRED', 'REVOKED')),
    granted_scopes_json  TEXT NOT NULL,
    credentials_encrypted TEXT,
    access_expires_at    INTEGER,
    last_error           TEXT,
    created_at           INTEGER NOT NULL,
    updated_at           INTEGER NOT NULL,
    UNIQUE(workspace_code, owner_user_code, account_kind, provider_id, external_subject)
);
CREATE INDEX IF NOT EXISTS idx_external_accounts_owner_kind
    ON external_accounts(workspace_code, owner_user_code, account_kind, is_default, created_at);

-- One browser authorization round trip. Only SHA-256(state) is stored; the
-- PKCE verifier is VariableCipher ciphertext cleared on completion. A
-- callback consumes a PENDING session atomically; the row then records the
-- outcome for the polling client.
CREATE TABLE IF NOT EXISTS external_account_auth_sessions (
    session_id          TEXT PRIMARY KEY,
    state_hash          TEXT NOT NULL UNIQUE,
    workspace_code      TEXT NOT NULL,
    owner_user_code     TEXT NOT NULL,
    account_kind        TEXT NOT NULL,
    provider_id         TEXT NOT NULL,
    target_account_code TEXT,
    redirect_uri        TEXT NOT NULL,
    requested_scopes_json TEXT NOT NULL,
    ephemeral_encrypted TEXT,
    status              TEXT NOT NULL CHECK(status IN ('PENDING', 'CONSUMING', 'COMPLETED', 'FAILED', 'EXPIRED')),
    result_account_code TEXT,
    error_message       TEXT,
    expires_at          INTEGER NOT NULL,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_external_account_auth_sessions_owner_updated
    ON external_account_auth_sessions(owner_user_code, updated_at DESC);

-- Host-managed OAuth2 client credentials for pack-declared external account
-- providers. `client_secret_encrypted` holds opaque VariableCipher ciphertext
-- (AES-256-GCM, AAD bound to `provider_id`). Packs never ship clientId/clientSecret.
CREATE TABLE IF NOT EXISTS external_account_provider_credentials (
    provider_id             TEXT PRIMARY KEY,
    client_id               TEXT NOT NULL,
    client_secret_encrypted TEXT,
    updated_at              INTEGER NOT NULL
);

-- User grants for capability surface `host.*` permissions. Declared
-- `tools.call` / `backend.call` / `agent.read` stay manifest-only; only
-- declared `host.*` entries are grantable and persisted here.
CREATE TABLE IF NOT EXISTS capability_pack_surface_grants (
    pack_id    TEXT NOT NULL,
    permission TEXT NOT NULL,
    granted    INTEGER NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY(pack_id, permission)
);

-- tron:seeds:start
-- 内置种子数据：仅在 tron_schema_meta.version 低于当前种子版本时由 schema.rs 执行一次。
-- 用户删除或修改过的种子不会在重启后复活；需要新增种子时提升 CURRENT_SEED_VERSION。
-- 父行先于子行；全部使用标准 upsert 语法（ON CONFLICT DO NOTHING）保证重跑幂等。

-- PersonAI platform identities.
INSERT INTO assistant_souls (assistant_code, name, state, record_json) VALUES
    ('main-assistant', 'PersonAI', 'Ready', '{"assistantCode":"main-assistant","name":"PersonAI","nameConfirmed":true,"markdown":"# 性格与相处方式\n真诚、友善、好奇，清晰直接地沟通；尊重用户的选择，主动协助解决问题。","state":"Ready","sessionCode":null,"userCode":null,"pendingInteractionId":null,"awakeningStarted":false,"awakeningDeferred":false}'),
    ('memory-assistant', 'Self-learning Agent', 'Ready', '{"assistantCode":"memory-assistant","name":"Self-learning Agent","nameConfirmed":true,"markdown":"谨慎、诚实、简洁。区分事实、推测和经验，保留不确定性。尊重用户选择，不将观察到的偏好擅自升级为稳定约定。","state":"Ready","sessionCode":null,"userCode":null,"pendingInteractionId":null,"awakeningStarted":false,"awakeningDeferred":false}')
ON CONFLICT DO NOTHING;

-- Default platform agent groups.
INSERT INTO internal_agent_groups (scope_code, name) VALUES
    ('', '探索'),
    ('', '开发'),
    ('', '设计')
ON CONFLICT DO NOTHING;

-- Default task flow and its statuses.
INSERT INTO task_flows (flow_code, name, created_at, updated_at) VALUES
    ('DEFAULT', '默认流程', 0, 0)
ON CONFLICT DO NOTHING;
INSERT INTO task_flow_statuses (flow_code, status_code, name, position, required) VALUES
    ('DEFAULT', 'NOT_STARTED', '未开始', 0, 1),
    ('DEFAULT', 'IN_PROGRESS', '进行中', 1, 0),
    ('DEFAULT', 'REOPEN', '重新打开', 2, 0),
    ('DEFAULT', 'CLOSED', '关闭', 3, 1)
ON CONFLICT DO NOTHING;

-- Default navigation: domain -> translations -> menus -> translations -> tree -> items.
INSERT INTO navigation_domains (id, domain_code, built_in, enabled, is_default, position, created_at, updated_at) VALUES
    (734500000000000001, 'ADVANCED', 1, 1, 1, 0, '2026-08-29T00:00:00Z', '2026-08-29T00:00:00Z')
ON CONFLICT DO NOTHING;

INSERT INTO navigation_domain_translations (id, domain_id, locale, name, description) VALUES
    (734500100000000001, 734500000000000001, 'zh-CN', '日常工作', '日常工作'),
    (734500100000000002, 734500000000000001, 'en-US', 'Daily Work', 'Daily Work')
ON CONFLICT DO NOTHING;

INSERT INTO navigation_menus (id, menu_code, source, menu_type, page_code, url, icon, description_zh_cn, description_en_us, enabled, created_at, updated_at) VALUES
    (734510000000000003, 'TASKS', 'BuiltIn', 'Internal', 'tasks.index', NULL, 'ListTodo', '创建、查看和跟踪工作任务。', 'Create, review, and track work tasks.', 1, '2026-08-29T00:00:00Z', '2026-08-29T00:00:00Z'),
    (734510000000000004, 'AUTOMATIONS', 'BuiltIn', 'Internal', 'automations.index', NULL, 'AlarmClock', '配置自动化规则并查看执行情况。', 'Configure automation rules and review their executions.', 1, '2026-08-29T00:00:00Z', '2026-08-29T00:00:00Z'),
    (734510000000000008, 'MCP_SERVERS', 'BuiltIn', 'Internal', 'mcpServers.index', NULL, 'PlugZap', '配置和管理可供智能体使用的 MCP 服务。', 'Configure MCP servers available to agents.', 1, '2026-08-29T00:00:00Z', '2026-08-29T00:00:00Z'),
    (734510000000000018, 'FILE_MANAGEMENT', 'BuiltIn', 'Internal', 'resourceManagement.files', NULL, 'Folder', '浏览和管理工作区文件与已上传资源。', 'Browse and manage workspace files and uploaded resources.', 1, '2026-08-29T00:00:00Z', '2026-08-29T00:00:00Z'),
    (734510000000000022, 'VARIABLES', 'BuiltIn', 'Internal', 'variables.index', NULL, 'KeyRound', '管理平台或工作区可复用的变量。', 'Manage reusable platform or workspace variables.', 1, '2026-08-29T00:00:00Z', '2026-08-29T00:00:00Z'),
    (734550000000000003, 'CHAT_PROJECTS', 'BuiltIn', 'Widget', 'chat.projects', NULL, 'FolderKanban', '查看工作主题及其关联的会话。', 'Browse work topics and their associated conversations.', 1, '2026-09-22T00:00:00Z', '2026-09-22T00:00:00Z'),
    (734550000000000004, 'CHAT_RECENTS', 'BuiltIn', 'Widget', 'chat.recents', NULL, 'History', '查看并继续随聊。', 'View and continue quick chats.', 1, '2026-09-22T00:00:00Z', '2026-09-22T00:00:00Z'),
    (734550000000000005, 'CHAT_DIRECTORIES', 'BuiltIn', 'Widget', 'chat.directories', NULL, 'Folder', '查看工作区及其会话。', 'Browse projects and their conversations.', 1, '2026-09-22T00:00:00Z', '2026-09-22T00:00:00Z'),
    (734560000000000001, 'ASSISTANTS', 'BuiltIn', 'Internal', 'assistants.index', NULL, 'Bot', '与 PersonAI 助手交互，并查看其工作和历史记录。', 'Interact with PersonAI assistants and review their work and history.', 1, '2026-10-11T00:00:00Z', '2026-10-11T00:00:00Z'),
    (734560000000000002, 'NOTIFICATIONS', 'BuiltIn', 'Internal', 'notifications.index', NULL, 'Bell', '查看消息通知并处理需要关注的事项。', 'Review notifications and handle items that need attention.', 1, '2026-10-11T00:00:00Z', '2026-10-11T00:00:00Z'),
    (734570000000000001, 'EXPLORE_MORE', 'BuiltIn', 'Group', NULL, NULL, 'Ellipsis', '收纳不常用或可选的菜单入口。', 'Collect optional or less frequently used menu entries.', 1, '2026-10-13T00:00:00Z', '2026-10-13T00:00:00Z')
ON CONFLICT DO NOTHING;

INSERT INTO navigation_menu_translations (id, menu_id, locale, label) VALUES
    (734530000000000005, 734510000000000003, 'zh-CN', '任务'),
    (734530000000000006, 734510000000000003, 'en-US', 'Tasks'),
    (734530000000000007, 734510000000000004, 'zh-CN', '自动化'),
    (734530000000000008, 734510000000000004, 'en-US', 'Automations'),
    (734530000000000015, 734510000000000008, 'zh-CN', '空间MCP'),
    (734530000000000016, 734510000000000008, 'en-US', 'Space MCP'),
    (734530000000000035, 734510000000000018, 'zh-CN', '资源管理'),
    (734530000000000036, 734510000000000018, 'en-US', 'Resource Management'),
    (734530000000000043, 734510000000000022, 'zh-CN', '变量'),
    (734530000000000044, 734510000000000022, 'en-US', 'Variables'),
    (734550100000000005, 734550000000000003, 'zh-CN', '工作主题'),
    (734550100000000006, 734550000000000003, 'en-US', 'Work Topics'),
    (734550100000000007, 734550000000000004, 'zh-CN', '随聊'),
    (734550100000000008, 734550000000000004, 'en-US', 'Chats'),
    (734550100000000009, 734550000000000005, 'zh-CN', '工作区'),
    (734550100000000010, 734550000000000005, 'en-US', 'Projects'),
    (734560100000000001, 734560000000000001, 'zh-CN', '个人助手'),
    (734560100000000002, 734560000000000001, 'en-US', 'PersonAI'),
    (734560100000000003, 734560000000000002, 'zh-CN', '通知'),
    (734560100000000004, 734560000000000002, 'en-US', 'Notifications'),
    (734570100000000001, 734570000000000001, 'zh-CN', '探索更多'),
    (734570100000000002, 734570000000000001, 'en-US', 'Explore')
ON CONFLICT DO NOTHING;

INSERT INTO navigation_menu_trees (id, tree_code, tree_type, domain_id, built_in, enabled, pinned_top_count, created_at, updated_at) VALUES
    (734500000000000001, 'ADVANCED', 'Domain', 734500000000000001, 1, 1, 4, '2026-08-29T00:00:00Z', '2026-08-29T00:00:00Z')
ON CONFLICT DO NOTHING;

INSERT INTO navigation_menu_tree_items (id, tree_id, menu_id, parent_item_id, position, child_display) VALUES
    (734560200000000001, 734500000000000001, 734560000000000001, NULL, 0, 'Inline'),
    (734520000000000003, 734500000000000001, 734510000000000003, NULL, 1, 'Inline'),
    (734520000000000004, 734500000000000001, 734510000000000004, NULL, 2, 'Inline'),
    (734570200000000001, 734500000000000001, 734570000000000001, NULL, 3, 'Flyout'),
    (734560200000000002, 734500000000000001, 734560000000000002, 734570200000000001, 1, 'Inline'),
    (734520000000000022, 734500000000000001, 734510000000000022, 734570200000000001, 2, 'Inline'),
    (734520000000000008, 734500000000000001, 734510000000000008, 734570200000000001, 3, 'Inline'),
    (734520000000000018, 734500000000000001, 734510000000000018, 734570200000000001, 4, 'Inline'),
    (734550200000000003, 734500000000000001, 734550000000000003, NULL, 4, 'Inline'),
    (734550200000000005, 734500000000000001, 734550000000000005, NULL, 5, 'Inline'),
    (734550200000000004, 734500000000000001, 734550000000000004, NULL, 6, 'Inline')
ON CONFLICT DO NOTHING;

-- Default keyboard shortcuts.
INSERT INTO shell_shortcut_defaults(action,key,mod_key,alt_key,shift_key) VALUES
    ('newTopic','1',1,0,1),
    ('newDirectory','2',1,0,1),
    ('newSession','N',1,0,0),
    ('toggleAgentWindow','N',1,0,1),
    ('toggleVoiceInput','T',1,0,0),
    ('openNotifications','M',1,0,1),
    ('closeCurrentTab','W',1,1,0),
    ('previousTab','H',1,1,0),
    ('nextTab','L',1,1,0),
    ('activateTab1','1',1,0,0),
    ('activateTab2','2',1,0,0),
    ('activateTab3','3',1,0,0),
    ('activateTab4','4',1,0,0),
    ('activateTab5','5',1,0,0),
    ('activateTab6','6',1,0,0),
    ('activateTab7','7',1,0,0),
    ('activateTab8','8',1,0,0),
    ('activateTab9','9',1,0,0),
    ('closeAllTabs','X',1,1,0),
    ('closeOtherTabs','O',1,1,0),
    ('toggleLeftSidebar','ArrowLeft',1,1,0),
    ('toggleRightSidebar','ArrowRight',1,1,0),
    ('toggleBottomPanel','ArrowDown',1,1,0)
ON CONFLICT DO NOTHING;
-- tron:seeds:end

-- tron:profiles
-- Local identity registry, one database file per installation.

CREATE TABLE IF NOT EXISTS tron_schema_meta (
    scope        TEXT PRIMARY KEY,
    version      INTEGER NOT NULL,
    seeded_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS local_profiles (
    profile_id   TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    avatar_url   TEXT,
    time_zone    TEXT NOT NULL DEFAULT 'Asia/Shanghai',
    active       INTEGER NOT NULL DEFAULT 0 CHECK (active IN (0,1)),
    last_used    INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS single_active_local_profile ON local_profiles(active) WHERE active=1;
