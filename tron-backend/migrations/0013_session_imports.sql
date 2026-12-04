-- tron:migration:0013_session_imports
-- External session import tracking (idempotent dedup + provenance) and onboarding state.

CREATE TABLE IF NOT EXISTS external_session_imports (
    provider TEXT NOT NULL CHECK (provider IN ('opencode', 'codex', 'dsh')),
    external_session_id TEXT NOT NULL,
    tron_session_code TEXT NOT NULL,
    external_workspace_key TEXT NULL,
    tron_workspace_code TEXT NOT NULL,
    original_cwd TEXT NULL,
    source_updated_at_ms INTEGER NOT NULL,
    source_turn_count INTEGER NOT NULL DEFAULT 0,
    imported_at_ms INTEGER NOT NULL,
    PRIMARY KEY (provider, external_session_id)
);

CREATE INDEX IF NOT EXISTS idx_external_session_imports_tron_session
    ON external_session_imports(tron_session_code);

CREATE TABLE IF NOT EXISTS session_import_onboarding_states (
    user_code TEXT PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('COMPLETED', 'DISMISSED', 'AUTO_SKIPPED')),
    updated_at_ms INTEGER NOT NULL
);
