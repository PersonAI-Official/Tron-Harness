-- Cache external CLI model catalogs per CLI agent and config identity.

-- tron:migration:0012_system_agent_model_caches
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
