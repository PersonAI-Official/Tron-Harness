-- tron:migration:0027_remove_long_term_memory
DELETE FROM platform_tool_permissions
WHERE tool_code LIKE 'assistant.memory_%'
   OR tool_code LIKE 'memory.%'
   OR json_extract(config_json, '$.domainCode') = 'assistant_memory'
   OR (json_extract(config_json, '$.domainCode') = 'harness_memory' AND tool_code LIKE 'memory.%');

DELETE FROM workspace_internal_agent_tool_assignments
WHERE tool_code LIKE 'assistant.memory_%'
   OR tool_code LIKE 'memory.%';

DELETE FROM platform_discovered_tools
WHERE tool_code LIKE 'assistant.memory_%'
   OR tool_code LIKE 'memory.%'
   OR json_extract(config_json, '$.domainCode') = 'assistant_memory'
   OR (json_extract(config_json, '$.domainCode') = 'harness_memory' AND tool_code LIKE 'memory.%')
   OR json_extract(config_json, '$.toolName') LIKE 'assistant_memory_%'
   OR json_extract(config_json, '$.toolName') LIKE 'memory_%';

DELETE FROM rag_record_tasks
WHERE corpus_id = 'memory-card';

DELETE FROM rag_corpora
WHERE corpus_id = 'memory-card';

DROP INDEX IF EXISTS idx_memory_records_query;
DROP TABLE IF EXISTS memory_records;
DROP INDEX IF EXISTS idx_memory_work_domains_status;
DROP TABLE IF EXISTS memory_work_domains;

UPDATE assistant_souls
SET record_json = json_set(record_json, '$.name', '自主学习')
WHERE assistant_code = 'memory-assistant'
  AND json_extract(record_json, '$.name') = '记忆整理';

-- Prompts are English-only; per-locale translations are removed.
DROP INDEX IF EXISTS idx_prompt_translations_locale;
DROP TABLE IF EXISTS prompt_translations;

-- tron:migration:local_provider_credentials
-- Each local profile now has its own provider_connections table.
DROP TABLE IF EXISTS person_ai_profile_credentials;

-- tron:local-profiles
CREATE TABLE IF NOT EXISTS local_profiles (
    profile_id TEXT PRIMARY KEY,
    display_name TEXT NOT NULL,
    avatar_url TEXT,
    time_zone TEXT NOT NULL DEFAULT 'Asia/Shanghai',
    active INTEGER NOT NULL DEFAULT 0 CHECK (active IN (0,1)),
    last_used INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS single_active_local_profile ON local_profiles(active) WHERE active=1;
