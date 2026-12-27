//! Command output capture. Explicit `captureToFile` requests keep using the
//! user-visible chat attachment store, while automatic overflow output is
//! persisted as a session-scoped framework offloaded artifact so it never
//! pollutes the chat attachment table.
use super::HostExecution;
use crate::application::resource::{ChatSessionAttachmentCreateCommand, ResourceService};
use async_trait::async_trait;
use eliteforge_agent_capability_official_local_first::tools::{
    ArtifactError, ArtifactStore, ArtifactStoreService, SessionAutoArtifactQuota,
};
use eliteforge_agent_core as fw;
use eliteforge_agent_official_plugin_tools_local as local;
use serde_json::json;
use std::io::{Seek, Write};
use std::sync::Arc;

/// Session quota for automatic command overflow artifacts: 64 MiB / 64 files.
const AUTO_OVERFLOW_QUOTA: SessionAutoArtifactQuota = SessionAutoArtifactQuota {
    max_total_bytes: SessionAutoArtifactQuota::DEFAULT_MAX_TOTAL_BYTES,
    max_files: SessionAutoArtifactQuota::DEFAULT_MAX_FILES,
};

/// Single automatic overflow artifact ceiling (10 MiB). This is deliberately
/// below the 64 MiB session quota so one huge command cannot consume the whole
/// session budget; `fileCapture.maxBytes` reports this cap to the model.
const AUTO_OVERFLOW_MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;

pub(super) struct CommandCapture(pub ResourceService);

struct SessionOutputFile {
    temporary: tempfile::NamedTempFile,
    resources: ResourceService,
    command: ChatSessionAttachmentCreateCommand,
    locale: String,
}

impl Write for SessionOutputFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.temporary.write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.temporary.flush()
    }
}

impl local::CommandOutputWriter for SessionOutputFile {
    fn publish(&mut self) -> Result<local::CommandOutputPublish, String> {
        self.temporary
            .as_file_mut()
            .rewind()
            .map_err(|error| error.to_string())?;
        let record = self
            .resources
            .store_chat_session_attachment(self.command.clone(), self.temporary.as_file_mut())
            .map_err(|error| {
                tron_i18n::t!(
                    "agent_runtime.tool.command_capture.publish_failed",
                    locale = self.locale.as_str(),
                    detail = error
                )
            })?;
        Ok(local::CommandOutputPublish::Published(json!({
            "kind": "session_attachment",
            "attachmentCode": record.attachment_code
        })))
    }
}

struct OverflowOutputFile {
    temporary: Option<tempfile::NamedTempFile>,
    store: Arc<dyn ArtifactStore>,
    lifecycle: Arc<dyn fw::SessionLifecycleStore>,
    session: String,
    handle: tokio::runtime::Handle,
    locale: String,
}

impl Write for OverflowOutputFile {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.temporary
            .as_mut()
            .ok_or_else(|| {
                std::io::Error::other("command output capture has already been published")
            })?
            .write(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self.temporary.as_mut() {
            Some(temporary) => temporary.flush(),
            None => Ok(()),
        }
    }
}

impl local::CommandOutputWriter for OverflowOutputFile {
    fn publish(&mut self) -> Result<local::CommandOutputPublish, String> {
        let mut temporary = self
            .temporary
            .take()
            .ok_or_else(|| "command output capture has already been published".to_owned())?;
        temporary
            .as_file_mut()
            .flush()
            .map_err(|error| error.to_string())?;
        // Sync durability is the store's responsibility: `put_file_path` copies
        // this temporary file and fsyncs the published artifact. Do not pay an
        // extra fsync on the throwaway spill file here.
        // Close the spill handle and keep the temporary path alive until the
        // store has streamed its bytes into artifact storage.
        let path = temporary.into_temp_path();
        let store = self.store.clone();
        let lifecycle = self.lifecycle.clone();
        let session = self.session.clone();
        // Background command captures can publish after their originating run
        // has ended, so the store token is per-publication rather than the
        // run's cancellation token. A cancelled store operation publishes
        // nothing and leaves no partial artifact.
        let cancellation = tokio_util::sync::CancellationToken::new();
        let locale = self.locale.clone();
        // `publish` runs on a blocking worker owned by the command task.
        self.handle.block_on(async move {
            let path_ref: &std::path::Path = path.as_ref();
            let metadata = match store
                .put_auto_overflow_file(
                    path_ref,
                    &session,
                    AUTO_OVERFLOW_QUOTA,
                    cancellation.clone(),
                )
                .await
            {
                Ok(metadata) => metadata,
                // Size/quota overflow or a deleted session: the capture is
                // skipped. The store leaves no artifact behind for these.
                Err(ArtifactError::TooLarge)
                | Err(ArtifactError::NotFound)
                | Err(ArtifactError::InvalidLimits(_)) => {
                    return Ok(local::CommandOutputPublish::SkippedQuota);
                }
                Err(error) => {
                    return Err(tron_i18n::t!(
                        "agent_runtime.tool.command_capture.publish_failed",
                        locale = locale.as_str(),
                        detail = error
                    ));
                }
            };
            // Local stores attach the artifact in the same transaction; other
            // stores rely on this explicit, idempotent attachment so the
            // output remains readable (and not orphaned).
            if let Err(error) = lifecycle
                .attach_artifact(&session, metadata.id.as_str(), true)
                .await
            {
                let _ = store.remove(&metadata.id, cancellation).await;
                return match error {
                    fw::StateError::NotFound => Ok(local::CommandOutputPublish::SkippedQuota),
                    error => Err(tron_i18n::t!(
                        "agent_runtime.tool.command_capture.publish_failed",
                        locale = locale.as_str(),
                        detail = error
                    )),
                };
            }
            Ok(local::CommandOutputPublish::Published(json!({
                "kind": "offloaded_output",
                "id": metadata.id.as_str()
            })))
        })
    }
}

fn lifecycle_store(run: &fw::RunContext) -> Option<Arc<dyn fw::SessionLifecycleStore>> {
    if let Some(service) = run.extensions.get::<fw::SessionLifecycleStoreService>() {
        return Some(service.0.clone());
    }
    run.extensions
        .get::<Arc<dyn fw::SessionLifecycleStore>>()
        .map(|store| store.as_ref().clone())
}

fn context_session(context: &crate::domain::agent::AgentRunContext) -> Result<&str, fw::ToolError> {
    context
        .conversation_code
        .as_deref()
        .filter(|code| !code.trim().is_empty())
        .ok_or_else(|| {
            fw::ToolError::Failed(
                tron_i18n::t!(
                    "agent_runtime.tool.file_access.session_required",
                    locale = context.locale.as_str()
                )
                .into_owned(),
            )
        })
}

#[async_trait]
impl local::CommandOutputCaptureProvider for CommandCapture {
    async fn create(
        &self,
        stream: &str,
        mode: local::CommandOutputCaptureMode,
        task_id: &str,
        run: &fw::RunContext,
    ) -> Result<local::CommandOutputFile, fw::ToolError> {
        let host = HostExecution::from_extensions(&run.extensions)
            .map_err(|error| fw::ToolError::Failed(error.to_string()))?;
        let context = host.state.lock().await.context.clone();
        let locale = context.locale.as_str();
        let session = context_session(&context)?;
        let resources = self.0.for_agent_in_workspace(
            context.agent_code.as_deref(),
            context.execution_workspace_code(),
        );
        let temporary = tempfile::NamedTempFile::new().map_err(|error| {
            fw::ToolError::Failed(tron_i18n::t!(
                "agent_runtime.tool.command_capture.create_failed",
                locale = locale,
                detail = error
            ))
        })?;
        match mode {
            local::CommandOutputCaptureMode::ExplicitCapture => {
                let max_bytes = resources.max_chat_session_attachment_bytes();
                let command = ChatSessionAttachmentCreateCommand {
                    workspace_code: context.workspace_code.clone(),
                    session_code: session.to_owned(),
                    attachment_code: format!("CMD-OUT-{:032X}", rand::random::<u128>()),
                    file_name: local::explicit_capture_file_name(task_id, stream),
                    content_type: "text/plain".into(),
                };
                Ok(local::CommandOutputFile {
                    writer: Box::new(SessionOutputFile {
                        temporary,
                        resources,
                        command,
                        locale: locale.into(),
                    }),
                    max_bytes,
                })
            }
            local::CommandOutputCaptureMode::AutoOverflow => {
                let store = run
                    .extensions
                    .get::<ArtifactStoreService>()
                    .ok_or_else(|| {
                        fw::ToolError::Failed(
                            tron_i18n::t!(
                                "agent_runtime.tool.command_capture.artifact_store_unavailable",
                                locale = locale
                            )
                            .into_owned(),
                        )
                    })?;
                let lifecycle = lifecycle_store(run).ok_or_else(|| {
                    fw::ToolError::Failed(
                        tron_i18n::t!(
                            "agent_runtime.tool.command_capture.artifact_store_unavailable",
                            locale = locale
                        )
                        .into_owned(),
                    )
                })?;
                let max_bytes = AUTO_OVERFLOW_MAX_FILE_BYTES
                    .min(AUTO_OVERFLOW_QUOTA.max_total_bytes)
                    .min(store.0.max_artifact_bytes() as u64)
                    .max(1);
                Ok(local::CommandOutputFile {
                    writer: Box::new(OverflowOutputFile {
                        temporary: Some(temporary),
                        store: store.0.clone(),
                        lifecycle,
                        session: session.to_owned(),
                        handle: tokio::runtime::Handle::current(),
                        locale: locale.into(),
                    }),
                    max_bytes,
                })
            }
        }
    }
}
