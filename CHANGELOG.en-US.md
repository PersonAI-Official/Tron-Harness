# Release notes

For each release, add `## [version] - YYYY-MM-DD` at the top of the entries.
The version must match `revision` in `version.properties`. Use level-three headings
and Markdown lists within each entry. Maintain Chinese content in `CHANGELOG.md`
and English content here. Both files must contain the same release versions.
The build bundles all released versions for offline reading, ordered newest first by version number.
Startup reminders show only the installed version; Settings shows the full history.
The dialog follows the interface language.

The current entry, `0.1.0-nightly`, is the early-preview (Nightly) baseline of the
Agent Framework and Tron architecture refactor. All earlier entries have been removed
and are no longer bundled with the installer.

## [0.1.0-nightly] - 2026-12-16

### Database architecture

- **Zero physical foreign keys**: Framework core tables and all Tron business tables no longer declare `FOREIGN KEY` / `REFERENCES ... ON DELETE`; only logical foreign-key columns and composite indexes remain. Related data is cleaned up and validated through explicit cascades performed by the storage layer inside the same transaction.
- **Zero SQLite dialect private SQL**: Removed `json_extract`, `json_set`, `json_each`, `json_valid`, `strftime` and triggers containing JSON functions. Every field that must be filtered, sorted, aggregated or partially updated in SQL is extracted into normalized scalar columns; pass-through payloads remain `TEXT` JSON columns deserialized by Rust. DDL and connection-level dialects are strictly confined to the storage adapter, keeping the schema ready for the PostgreSQL capability pack.
- **Physical three-way split**: Core business and Agent data (`tron.db`), high-frequency observability data (a separate `telemetry.db` with TTL cleanup) and large files or results (the local file system under `artifacts/`) are stored separately.

### Framework and Tron storage boundary

- **All storage access goes through Framework contracts**: `tron-backend` no longer runs raw SQL or cross-database `JOIN`s against `ef_*` / `ef_telemetry_*` tables through `host.shared_database()`. Access to Agent sessions, runs, history, interactions, context, summaries, large objects, metrics and traces is 100% performed through the abstract Traits of `eliteforge-agent-core` / `contracts`.
- **Standardized TelemetryStore**: Trace filtering, root span lookup, aggregation by workspace / session / agent attributes and ancestor traversal are now standard `TelemetryStore` methods, backed by relational attribute index tables instead of host-side `json_extract` function indexes and direct SQLite connections.

### Single source of truth and active checkpoints

- **Active-only checkpoints**: `ef_run_checkpoints` keeps only the cursors of running or approval-waiting runs. A cursor is deleted in the same transaction when its run reaches a terminal state, so the table holds 0 rows while idle.
- **Messages and tool calls as the single source**: `ef_messages` + `ef_tool_calls` serve both the UI and the model context. The new `model_context_json` column physically isolates provider-private context.
- **Removed redundant tables**: `ef_events`, `ef_conversations` and `ef_history_transcript_spans` are gone.

### Schema and short-term memory

- **Single canonical schema file**: `tron-backend/migrations/nightly.sql` replaces the incremental `0001`–`0017` migrations and also removes legacy tables, every trigger and dialect-specific `CHECK` constraints.
- **Short-term memory inspection and live replay**: Added the `context_snapshots` table (deduplicated through `context_snapshot_blobs`, keeping only the most recent entries per session) to replace `ef_events('tron.context-view')`. Live AG-UI SSE streaming now uses an in-memory `ProtocolBuffer` and is no longer persisted for replay.

### Release and upgrade

- **Nightly pre-release channel**: The product version is `0.1.0-nightly`. Builds are triggered by the rolling `nightly` tag or `*-nightly` tags, and the GitHub Release is marked as a pre-release (`--prerelease`) titled `Nightly (0.1.0-nightly)`. Formal version tags must still match `version.properties` and are published as non-prerelease versions.
- **No data migration**: This refactor does not migrate existing data. Clear the `~/.tron` directory before upgrading and let the app reinitialize it.
