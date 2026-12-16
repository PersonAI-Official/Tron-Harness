-- Changes after 1.1.4. All incremental SQL before the next release tag lives in this file.

-- tron:migration:0025_capability_queue_install
-- Support asynchronous capability center install/update items in the durable queue.
ALTER TABLE capability_queue_items ADD COLUMN release_id TEXT;
ALTER TABLE capability_queue_items ADD COLUMN expected_installed_version TEXT;
ALTER TABLE capability_queue_items ADD COLUMN expected_sha256 TEXT;

-- tron:migration:0026_remove_skill_rag
-- Remove retired skill RAG index state table and diagnostics.
DROP INDEX IF EXISTS idx_skill_rag_index_states_status;
DROP TABLE IF EXISTS skill_rag_index_states;
DELETE FROM rag_diagnostics WHERE corpus_id = 'skill';

-- tron:migration:0027_observability_settings_defaults
-- Update persisted observability retention defaults after upgrade.
UPDATE platform_observability_settings
SET config_json = json_set(
    config_json,
    '$.traceRetentionDays', 1,
    '$.metricRetentionDays', 1,
    '$.maxTraceRecords', 500000,
    '$.maxDiskMb', 512
)
WHERE id = 1 AND json_valid(config_json);
