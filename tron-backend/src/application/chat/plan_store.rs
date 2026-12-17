//! Session plan persistence shared by the HTTP-facing service and the host's
//! `save_plan` capability store. The Markdown body lives in the managed session
//! directory; SQLite holds the searchable metadata and lifecycle state.

use crate::{
    application::agent::FrameworkHost,
    application::chat::ChatRepository,
    domain::chat::{
        ArtifactAction, ChatError, ChatSession, SaveSessionPlanInput, SessionArtifactEntry,
        SessionPlanDocument, SessionPlanMetadata, SessionPlanStatus,
    },
    shared::time::current_timestamp,
};

/// Maximum accepted plan title length in characters.
const MAX_PLAN_TITLE_CHARS: usize = 200;
/// Maximum accepted plan summary length in characters.
const MAX_PLAN_SUMMARY_CHARS: usize = 500;
/// Maximum length of an automatically derived summary in characters.
const FALLBACK_SUMMARY_CHARS: usize = 240;
/// Maximum accepted plan Markdown size in UTF-8 bytes.
pub(crate) const MAX_PLAN_BYTES: usize = 256 * 1024;

/// Trim and validate a save request before anything is written to disk or SQLite.
fn normalize_save_input(input: SaveSessionPlanInput) -> Result<SaveSessionPlanInput, ChatError> {
    let title = input.title.trim().to_owned();
    if title.is_empty() {
        return Err(ChatError::PlanInvalidInput("title is required".into()));
    }
    if title.chars().count() > MAX_PLAN_TITLE_CHARS {
        return Err(ChatError::PlanInvalidInput(format!(
            "title must be at most {MAX_PLAN_TITLE_CHARS} characters"
        )));
    }
    let content = input.content.trim().to_owned();
    if content.is_empty() {
        return Err(ChatError::PlanInvalidInput("content is required".into()));
    }
    if content.len() > MAX_PLAN_BYTES {
        return Err(ChatError::PlanContentTooLarge);
    }
    let summary = input
        .summary
        .map(|summary| summary.trim().to_owned())
        .filter(|summary| !summary.is_empty());
    if let Some(summary) = &summary
        && summary.chars().count() > MAX_PLAN_SUMMARY_CHARS
    {
        return Err(ChatError::PlanInvalidInput(format!(
            "summary must be at most {MAX_PLAN_SUMMARY_CHARS} characters"
        )));
    }
    let summary = summary.or_else(|| Some(derive_summary(&content, &title)));
    Ok(SaveSessionPlanInput {
        title,
        summary,
        content,
        run_code: input.run_code.filter(|code| !code.trim().is_empty()),
    })
}

/// Extract the first meaningful Markdown paragraph as a compact plain-text
/// summary. Falls back to the title so plan cards always have readable text.
fn derive_summary(content: &str, title: &str) -> String {
    let mut paragraph = String::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        // Skip leading headings so the summary starts with the actual prose.
        let stripped = trimmed.trim_start_matches('#').trim();
        if stripped.is_empty() {
            continue;
        }
        let mut plain = stripped
            .trim_start_matches(['-', '*', '+', '>'])
            .trim()
            .to_owned();
        for marker in ["**", "__", "`", "*", "_"] {
            plain = plain.replace(marker, "");
        }
        if plain.is_empty() {
            continue;
        }
        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        paragraph.push_str(&plain);
    }
    let text = if paragraph.trim().is_empty() {
        title.to_owned()
    } else {
        paragraph.trim().to_owned()
    };
    truncate_chars(&text, FALLBACK_SUMMARY_CHARS)
}

fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let mut truncated: String = text.chars().take(limit.saturating_sub(1)).collect();
    truncated.push('…');
    truncated
}

/// Write the session plan body and upsert its metadata. Shared by `ChatService`
/// and the host run-scoped store.
pub(crate) fn save_plan_with_repository(
    host: &FrameworkHost,
    repository: &mut dyn ChatRepository,
    session: &ChatSession,
    input: SaveSessionPlanInput,
) -> Result<SessionPlanMetadata, ChatError> {
    let input = normalize_save_input(input)?;
    let existing = repository.get_session_plan(&session.session_code)?;
    let now = current_timestamp();
    let (relative_path, content_sha256, byte_size) = host
        .write_session_plan_file(session.user_code.as_deref(), &session.session_code, &input.content)
        .map_err(|error| {
            tracing::warn!(session_code = %session.session_code, %error, "could not write session plan file");
            ChatError::StorageFailure
        })?;
    let metadata = SessionPlanMetadata {
        plan_id: existing
            .as_ref()
            .map(|plan| plan.plan_id.clone())
            .unwrap_or_else(|| format!("plan_{}", eliteforge_agent_core::RunId::new_v4())),
        session_code: session.session_code.clone(),
        title: input.title,
        summary: input.summary,
        status: SessionPlanStatus::Draft,
        revision: existing.as_ref().map_or(1, |plan| plan.revision + 1),
        relative_path,
        content_sha256,
        byte_size,
        last_run_code: input
            .run_code
            .or_else(|| existing.as_ref().and_then(|plan| plan.last_run_code.clone())),
        approved_revision: existing.as_ref().and_then(|plan| plan.approved_revision),
        approved_at: existing.as_ref().and_then(|plan| plan.approved_at.clone()),
        created_at: existing
            .as_ref()
            .map(|plan| plan.created_at.clone())
            .unwrap_or_else(|| now.clone()),
        updated_at: now,
    };
    repository.upsert_session_plan(&metadata)
}

/// Load the session's metadata and plan Markdown. A metadata row whose file is
/// unexpectedly missing is reported as a storage failure instead of pretending
/// the plan never existed.
pub(crate) fn load_plan_with_repository(
    host: &FrameworkHost,
    repository: &mut dyn ChatRepository,
    session: &ChatSession,
) -> Result<Option<SessionPlanDocument>, ChatError> {
    let Some(metadata) = repository.get_session_plan(&session.session_code)? else {
        return Ok(None);
    };
    let content = host
        .read_session_plan_file(session.user_code.as_deref(), &session.session_code)
        .map_err(|error| {
            tracing::warn!(session_code = %session.session_code, %error, "could not read session plan file");
            ChatError::StorageFailure
        })?;
    let Some(content) = content else {
        tracing::warn!(
            session_code = %session.session_code,
            "session plan metadata exists but its Markdown file is missing"
        );
        return Err(ChatError::StorageFailure);
    };
    Ok(Some(SessionPlanDocument { metadata, content }))
}

/// Public artifact projection for one session, newest run bucket first.
pub(crate) fn list_artifacts_with_repository(
    repository: &mut dyn ChatRepository,
    session_code: &str,
) -> Result<Vec<SessionArtifactEntry>, ChatError> {
    repository.get_session(session_code)?;
    let by_run = repository.artifacts_by_session(session_code)?;
    let mut entries = Vec::new();
    for (run_code, records) in by_run.into_iter().rev() {
        for record in records {
            entries.push(SessionArtifactEntry {
                run_code: run_code.clone(),
                item: record.public_item(&ArtifactAction::PORTABLE),
            });
        }
    }
    Ok(entries)
}

/// Host-facing entry point used by the `save_plan` capability store.
pub(crate) async fn save_session_plan_for_host(
    host: &FrameworkHost,
    session_code: &str,
    input: SaveSessionPlanInput,
) -> Result<SessionPlanMetadata, ChatError> {
    let mut repository = crate::adapters::outbound::persistence::sqlite::SqliteChatRepository::with_host(
        host.clone(),
    )?;
    let session = repository.get_session(session_code)?;
    save_plan_with_repository(host, &mut repository, &session, input)
}

/// Host-facing entry point used before a run starts to snapshot the plan for
/// the context contributor.
pub(crate) async fn load_session_plan_for_host(
    host: &FrameworkHost,
    session_code: &str,
) -> Result<Option<SessionPlanDocument>, ChatError> {
    let mut repository = crate::adapters::outbound::persistence::sqlite::SqliteChatRepository::with_host(
        host.clone(),
    )?;
    let session = repository.get_session(session_code)?;
    load_plan_with_repository(host, &mut repository, &session)
}
