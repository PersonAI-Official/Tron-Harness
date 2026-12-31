use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

use serde_json::{Value, json};

use crate::{
    application::{
        agent::{
            ActiveRunRegistry, AgentInvocationCommand, AgentInvocationError, AgentInvocationResult,
            AgentInvocationService, AgentSteerInput, ModelStreamSink,
        },
        chat::{
            ChatRepository, ChatResumeEntry, ChatSendResult, ChatSessionAttachmentUploadCommand,
            ChatSessionQuery, ChatSteerError, ChatSteerResult, CreateChatSessionCommand,
            SendChatMessageCommand, SessionWorkspace, SteerChatMessageCommand,
            UpdateChatSessionCommand,
        },
        llm::LlmRuntimeService,
        model_router::LlmModelRouter,
        project::ProjectService,
        prompt::PromptService,
        resource::{ChatSessionAttachmentCreateCommand, ResourceService},
    },
    domain::agent::{AgentExecutionScope, AgentModelConfig, ModelTokenUsage},
    domain::chat::{
        ChatError, ChatMessage, ChatMessageAttachment, ChatMessageChannel, ChatMessageRole,
        ChatSession, ChatSessionGroup, ChatSessionSourceType, ChatSessionStatus,
        ChatUserInputOption, ChatUserInputQuestion, ChatUserInputRequest,
        ChatUserInputRequestStatus,
    },
    domain::model_provider::{ModelSelection, ProviderModelQuality},
    domain::resource::{ChatSessionAttachmentRecord, ResourceError},
    shared::{
        event_bus::EventBusHandle,
        id::{SnowflakeIdProvider, SnowflakedSnowflakeIdProvider},
        time::current_timestamp,
    },
};

use super::{
    attachments::normalize_chat_attachments,
    title::{DEFAULT_MANUAL_SESSION_TITLE, should_generate_manual_session_title},
};

const MAIN_AGENT_CODE: &str = "main-agent";
const MAX_AGENT_ATTACHMENT_TEXT_CHARS: usize = 256 * 1024;
static SESSION_RUN_COORDINATOR: OnceLock<Mutex<BTreeSet<String>>> = OnceLock::new();
static CHAT_SERVICE_COORDINATOR_NAMESPACE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub struct ChatService {
    assistants: Arc<std::sync::OnceLock<crate::application::assistant::AssistantService>>,
    repository: Arc<Mutex<Box<dyn ChatRepository>>>,
    /// Framework host for session management run control (threads, children).
    framework_host: Option<crate::application::agent::FrameworkHost>,
    pub(super) prompt_service: Option<PromptService>,
    pub(super) llm_router: Option<LlmModelRouter>,
    pub(super) event_bus: EventBusHandle,
    resources: Option<ResourceService>,
    projects: Option<ProjectService>,
    directories: Option<crate::application::directory::DirectoryService>,
    topics: Option<crate::application::topic::TopicService>,
    skills: Option<crate::application::skill::SkillRegistryService>,
    execution_memory: Option<crate::application::short_term_memory::ShortTermMemoryService>,
    id_provider: Arc<dyn SnowflakeIdProvider>,
    coordinator_namespace: u64,
    pub(super) active_runs: ActiveRunRegistry,
    session_changes: tokio::sync::broadcast::Sender<ChatSessionChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatSessionChangeKind {
    MetadataChanged,
    RunStarted,
    RunFinished,
    HistoryChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSessionChange {
    pub workspace_code: String,
    pub session_code: Option<String>,
    pub assistant_code: Option<String>,
    pub kind: ChatSessionChangeKind,
    pub run_code: Option<String>,
}

pub(super) struct SessionRunNotificationGuard {
    sender: tokio::sync::broadcast::Sender<ChatSessionChange>,
    workspace_code: String,
    session_code: String,
    assistant_code: Option<String>,
    run_code: String,
}

impl Drop for SessionRunNotificationGuard {
    fn drop(&mut self) {
        if self.workspace_code.is_empty() && self.assistant_code.is_none() {
            return;
        }
        let _ = self.sender.send(ChatSessionChange {
            workspace_code: std::mem::take(&mut self.workspace_code),
            session_code: Some(std::mem::take(&mut self.session_code)),
            assistant_code: self.assistant_code.take(),
            kind: ChatSessionChangeKind::RunFinished,
            run_code: Some(std::mem::take(&mut self.run_code)),
        });
    }
}

fn assistant_code_from_source(source_code: Option<&str>) -> Option<String> {
    source_code
        .and_then(|source| source.strip_prefix("__assistant:"))
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
}

pub(super) struct GoalContinuationResult {
    pub(super) messages: Vec<ChatMessage>,
    pub(super) user_input_request: Option<ChatUserInputRequest>,
    // The actual last product child retains its native identity/status/schema.
    // None means that no continuation result replaced the initial invocation.
    pub(super) final_run: Option<AgentInvocationResult>,
}
impl GoalContinuationResult {
    pub(super) fn merge_into(
        self,
        run: &mut AgentInvocationResult,
        messages: &mut Vec<ChatMessage>,
        user_input_request: &mut Option<ChatUserInputRequest>,
    ) {
        messages.extend(self.messages);
        *user_input_request = user_input_request.take().or(self.user_input_request);
        if let Some(final_run) = self.final_run {
            *run = final_run;
        }
    }
}

impl ChatService {
    pub(crate) fn bind_assistants(&self, service:crate::application::assistant::AssistantService) {let _=self.assistants.set(service);}

    pub fn new(repository: impl ChatRepository + 'static) -> Self {
        Self::with_id_provider(
            repository,
            Arc::new(SnowflakedSnowflakeIdProvider::default()),
        )
    }

    pub fn with_id_provider(
        repository: impl ChatRepository + 'static,
        id_provider: Arc<dyn SnowflakeIdProvider>,
    ) -> Self {
        Self {
            assistants: Arc::new(std::sync::OnceLock::new()),
            repository: Arc::new(Mutex::new(Box::new(repository))),
            framework_host: None,
            prompt_service: None,
            llm_router: None,
            event_bus: EventBusHandle::disabled(),
            resources: None,
            projects: None,
            directories: None,
            topics: None,
            execution_memory: None,
            skills: None,
            id_provider,
            coordinator_namespace: CHAT_SERVICE_COORDINATOR_NAMESPACE
                .fetch_add(1, Ordering::Relaxed),
            active_runs: ActiveRunRegistry::new(),
            session_changes: tokio::sync::broadcast::channel(256).0,
        }
    }

    pub fn subscribe_session_changes(&self) -> tokio::sync::broadcast::Receiver<ChatSessionChange> {
        self.session_changes.subscribe()
    }

    pub(super) fn notify_session_changed(&self, workspace_code: impl AsRef<str>) {
        let code = workspace_code.as_ref().trim();
        if !code.is_empty() {
            let _ = self.session_changes.send(ChatSessionChange {
                workspace_code: code.to_owned(),
                session_code: None,
                assistant_code: None,
                kind: ChatSessionChangeKind::MetadataChanged,
                run_code: None,
            });
        }
    }

    pub(super) fn notify_session_event(
        &self,
        session: &ChatSession,
        kind: ChatSessionChangeKind,
        run_code: Option<String>,
    ) {
        let workspace_code = session.workspace_code.trim().to_owned();
        let assistant_code = assistant_code_from_source(session.source_code.as_deref());
        if workspace_code.is_empty() && assistant_code.is_none() {
            return;
        }
        let _ = self.session_changes.send(ChatSessionChange {
            workspace_code,
            session_code: Some(session.session_code.clone()),
            assistant_code,
            kind,
            run_code,
        });
    }

    pub(super) fn notify_session_event_by_code(
        &self,
        session_code: &str,
        kind: ChatSessionChangeKind,
        run_code: Option<String>,
    ) {
        if let Ok(session) = self.repository().get_session(session_code) {
            self.notify_session_event(&session, kind, run_code);
        }
    }

    pub(super) fn start_session_run_notification(
        &self,
        session: &ChatSession,
        run_code: &str,
    ) -> SessionRunNotificationGuard {
        let workspace_code = session.workspace_code.trim().to_owned();
        let assistant_code = assistant_code_from_source(session.source_code.as_deref());
        if !workspace_code.is_empty() || assistant_code.is_some() {
            let _ = self.session_changes.send(ChatSessionChange {
                workspace_code: workspace_code.clone(),
                session_code: Some(session.session_code.clone()),
                assistant_code: assistant_code.clone(),
                kind: ChatSessionChangeKind::RunStarted,
                run_code: Some(run_code.to_owned()),
            });
        }
        SessionRunNotificationGuard {
            sender: self.session_changes.clone(),
            workspace_code,
            session_code: session.session_code.clone(),
            assistant_code,
            run_code: run_code.to_owned(),
        }
    }

    pub fn clone_with_id_provider(&self, id_provider: Arc<dyn SnowflakeIdProvider>) -> Self {
        Self {
            assistants: self.assistants.clone(),
            repository: self.repository.clone(),
            framework_host: self.framework_host.clone(),
            prompt_service: self.prompt_service.clone(),
            llm_router: self.llm_router.clone(),
            event_bus: self.event_bus.clone(),
            resources: self.resources.clone(),
            projects: self.projects.clone(),
            directories: self.directories.clone(),
            topics: self.topics.clone(),
            execution_memory: self.execution_memory.clone(),
            skills: self.skills.clone(),
            id_provider,
            coordinator_namespace: self.coordinator_namespace,
            active_runs: self.active_runs.clone(),
            session_changes: self.session_changes.clone(),
        }
    }

    pub fn with_active_runs(mut self, active_runs: ActiveRunRegistry) -> Self {
        self.active_runs = active_runs;
        self
    }

    pub fn with_framework_host(mut self, host: crate::application::agent::FrameworkHost) -> Self {
        self.framework_host = Some(host);
        self
    }

    pub(super) fn framework_host(&self) -> Option<&crate::application::agent::FrameworkHost> {
        self.framework_host.as_ref()
    }

    pub fn with_resources(mut self, resources: ResourceService) -> Self {
        self.resources = Some(resources);
        self
    }

    pub fn with_projects(mut self, projects: ProjectService) -> Self {
        self.projects = Some(projects);
        self
    }

    pub fn with_directories(mut self, directories: crate::application::directory::DirectoryService) -> Self {
        self.directories = Some(directories);
        self
    }

    pub fn with_topics(mut self, topics: crate::application::topic::TopicService) -> Self {
        self.topics = Some(topics);
        self
    }

    pub fn with_prompt_service(mut self, prompt_service: PromptService) -> Self {
        self.prompt_service = Some(prompt_service);
        self
    }

    pub fn with_llm_router(mut self, router: LlmModelRouter) -> Self {
        self.llm_router = Some(router);
        self
    }

    pub fn with_event_bus(mut self, event_bus: EventBusHandle) -> Self {
        self.event_bus = event_bus;
        self
    }
}
