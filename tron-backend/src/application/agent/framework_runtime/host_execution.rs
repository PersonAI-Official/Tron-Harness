//! Native preparation and execution use one SDK owner through product completion.
use super::*;
use eliteforge_agent_official_plugin_goal::GoalFrameworkExt;
use tron_i18n::t;
impl FrameworkHost {
    pub(super) fn attach_skill_access(
        &self,
        context: &AgentRunContext,
        request: &mut fw::RunRequest,
    ) -> Result<(), fw::AgentError> {
        let mut allowed_names: Option<std::collections::BTreeSet<String>> = None;
        if let Some(skills) = self.0.skill_registry.get() {
            let agent = context.agent_code.as_deref().unwrap_or("main-agent");
            let mut names: std::collections::BTreeSet<String> = skills
                .effective_agent_skill_names(agent)
                .map_err(|e| fw::AgentError::InvalidConfiguration(e.to_string()))?;
            // The negotiated Framework A2UI skill belongs to its capability
            // pack, not the user's independently assigned skill registry.
            if request
                .extensions
                .get::<eliteforge_agent_official_plugin_a2ui::A2uiRunOptions>()
                .is_some()
                && super::host_pack_registry::host_pack_registry().pack_skills_enabled(
                    eliteforge_agent_official_plugin_a2ui::A2UI_PACK_ID,
                    |id| self.is_implementation_enabled(id),
                )
            {
                names.insert(eliteforge_agent_official_plugin_a2ui::A2UI_SKILL_NAME.into());
            }
            allowed_names = Some(names);
            request
                .extensions
                .insert(crate::application::skill::SkillAgentIdentity(agent.into()));
        }
        // SEP-2640 skills served by the MCP connections materialized for this
        // run: the same snapshot auto-grants their namespaced names so the
        // model can load them progressively, while the providers themselves
        // (and their open MCP clients) are released with the run's leases.
        if let Some(attachments) = &context.run_skill_attachments {
            let names = allowed_names.get_or_insert_with(Default::default);
            names.extend(attachments.skill_names.iter().cloned());
            request.extensions.insert(attachments.providers.clone());
        }
        if let Some(names) = allowed_names {
            request.extensions.insert(fw::SkillAccess { names });
        }
        Ok(())
    }
    pub(super) async fn run_inner(
        &self,
        harness: ReactAgent,
        mut context: AgentRunContext,
        sink: Option<ModelStreamSink>,
        steering: Option<ActiveRunControl>,
        registration: host_control::NativeRegistration,
    ) -> Result<AgentRunResult, AgentError> {
        self.prepare_working_directory(&mut context)
            .map_err(AgentError::InvalidConfiguration)?;
        crate::application::agent::execution_context::sync_execution_context(&mut context);
        // Artifact delivery is run-scoped: the collector lives in memory, the
        // host inserts it as a trusted run extension, and only the settled run
        // snapshot reaches persistence.
        let artifact_config = tron_harness_capability::ArtifactDeliveryConfig::default();
        let artifact_collector = Arc::new(tron_harness_capability::RunArtifactCollector::new(
            artifact_config.max_files_per_run,
        ));
        let artifact_root = context
            .execution_scope
            .local_directory
            .as_deref()
            .map(PathBuf::from);
        collaboration::authorize_tools(self, &mut context);
        let admission = self.0.config_lock.lock().await;
        let _runtime_lease = self.0.runtime_access.read().await;
        self.ensure_open()
            .map_err(AgentError::InvalidConfiguration)?;
        registration.ensure_active()?;
        crate::adapters::outbound::persistence::sqlite::SqliteChatRepository::ensure_run_session(
            self, &context,
        )
        .await
        .map_err(|e| AgentError::InvalidConfiguration(e.to_string()))?;
        if let Some(session_code) = context.conversation_code.as_deref() {
            self.recover_interrupted_checkpoint(session_code).await?;
        }
        let mut lifecycle = host_run::ProductLifecycle::start(&harness, &context)?;
        let agent = if let Some(code) = context.agent_code.as_deref() {
            self.internal_agent(&context.workspace_code, code)
                .await
                .map_err(map_error)?
        } else {
            self.agent().await.map_err(map_error)?.clone()
        };
        let session = context
            .conversation_code
            .clone()
            .unwrap_or_else(|| context.run_code.clone());
        // The persisted plan belongs to the root chat session. Collaboration
        // threads, subagents and other owned child runs never lease `save_plan`
        // and never load the plan snapshot, even when they inherit plan mode.
        let plan_session_code = session_plan_root_session_code(&context);
        let memory_input = context
            .short_term_memory
            .as_ref()
            .and_then(|memory| memory.current_input_message.as_ref());
        let (history, current) = if let Some(input) = memory_input {
            let history = if context.messages.last().is_some_and(|last| last == input) {
                &context.messages[..context.messages.len() - 1]
            } else {
                &context.messages[..]
            };
            (history, input)
        } else {
            let current = context
                .messages
                .iter()
                .rposition(|message| message.role == "user")
                .ok_or_else(|| {
                    AgentError::InvalidConfiguration("run requires a current user message".into())
                })?;
            if current + 1 != context.messages.len() {
                return Err(AgentError::InvalidConfiguration(
                    "current input must follow the prepared conversation history".into(),
                ));
            }
            (&context.messages[..current], &context.messages[current])
        };
        let prefix_len = context.short_term_memory.as_ref().map_or_else(
            || {
                history
                    .iter()
                    .take_while(|message| super::super::messages::is_prompt_prefix(message))
                    .count()
            },
            |memory| memory.prompt_prefix.len().min(history.len()),
        );
        let history = super::super::messages::encode_history(&history[prefix_len..])
            .map_err(AgentError::InvalidConfiguration)?;
        let input = super::super::messages::encode(current)
            .map_err(AgentError::InvalidConfiguration)?
            .content;
        let answers = host_interactions::answers_from_parts(&current.parts)?;
        let a2ui_options = current
            .parts
            .iter()
            .find_map(|part| {
                if let crate::domain::agent::AgentMessagePart::Context {
                    kind,
                    metadata: Some(metadata),
                    ..
                } = part
                    && kind == "tron_interaction_response"
                {
                    return metadata.get("a2uiClientCapabilities").and_then(|v| {
                        serde_json::from_value::<
                            eliteforge_agent_official_plugin_a2ui::A2uiClientCapabilities,
                        >(v.clone())
                        .ok()
                    });
                }
                None
            })
            .filter(|c| {
                c.version == eliteforge_agent_official_plugin_a2ui::VERSION
                    && c.catalog_ids.iter().any(|id| {
                        [
                            eliteforge_agent_official_plugin_a2ui::AGENT_CATALOG_ID,
                            eliteforge_agent_official_plugin_a2ui::MINIMAL_CATALOG_ID,
                        ]
                        .contains(&id.as_str())
                    })
            });
        let a2ui_options = a2ui_options.filter(|_| {
            self.0
                .framework
                .get()
                .and_then(|framework| framework.services().ok())
                .is_some_and(|services| {
                    services
                        .get::<eliteforge_agent_official_plugin_a2ui::A2uiService>()
                        .is_some()
                        && services
                            .providers::<eliteforge_agent_official_plugin_a2ui::A2uiService>()
                            .into_iter()
                            .any(|id| self.is_implementation_enabled(id))
                })
        });
        let key = fw::ConversationKey::new(&session);
        let snapshot = agent.conversation(&key).await.map_err(map_error)?;
        if snapshot.revision == 0 && !history.is_empty() {
            agent
                .append_conversation(&key, 0, history)
                .await
                .map_err(map_error)?;
        }
        let compact = current
            .plain_text_content()
            .trim()
            .eq_ignore_ascii_case("/compact")
            || context
                .short_term_memory
                .as_ref()
                .and_then(|memory| memory.input_metadata.as_ref())
                .and_then(|metadata| metadata.get("contextCompaction"))
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
        let mut request = fw::RunRequest::new(&session, input).with_locale(context.locale.as_str());
        if let Some(control) = steering.as_ref() {
            request.extensions.insert(control.execution_mode_state());
        }
        if compact {
            request.extensions.insert(fw::ContextCompactionRequest);
        }
        let memory = context.short_term_memory.as_ref();
        request.annotations = memory
            .and_then(|input| input.input_metadata.as_ref())
            .and_then(|metadata| metadata.get("annotations"))
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| AgentError::InvalidConfiguration("invalid annotations".into()))?
            .unwrap_or_default();
        request.requested_skills = memory
            .and_then(|input| input.input_metadata.as_ref())
            .and_then(|metadata| metadata.get("requestedSkills"))
            .map(|value| serde_json::from_value(value.clone()))
            .transpose()
            .map_err(|_| AgentError::InvalidConfiguration("invalid requested skills".into()))?
            .unwrap_or_default();
        let runtime_input = memory.filter(|input| input.input_kind != "USER_PROMPT");
        let source = runtime_input
            .and_then(|input| input.input_metadata.as_ref())
            .and_then(|metadata| metadata.get("source"))
            .and_then(serde_json::Value::as_str)
            .or_else(|| runtime_input.map(|input| input.input_kind.as_str()))
            .unwrap_or("UserMessage");
        let sender = if runtime_input.is_some() {
            fw::MessageSender {
                kind: "SYSTEM".into(),
                id: Some(source.into()),
                display_name: Some(match source {
                    "Heartbeat" => t!(
                        "agent_runtime.message.sender.system_heartbeat",
                        locale = context.locale.as_str()
                    )
                    .into_owned(),
                    "TaskReminder" => t!(
                        "agent_runtime.message.sender.task_reminder",
                        locale = context.locale.as_str()
                    )
                    .into_owned(),
                    "ThreadFeedback" => t!(
                        "agent_runtime.message.sender.thread_feedback",
                        locale = context.locale.as_str()
                    )
                    .into_owned(),
                    "UserMessage" => t!(
                        "agent_runtime.message.sender.user",
                        locale = context.locale.as_str()
                    )
                    .into_owned(),
                    _ => t!(
                        "agent_runtime.message.sender.memory_maintenance",
                        locale = context.locale.as_str()
                    )
                    .into_owned(),
                }),
                avatar_url: None,
            }
        } else if let Some(override_sender) = context.message_sender_override.clone() {
            override_sender
        } else {
            fw::MessageSender {
                kind: "HUMAN".into(),
                id: context.user_code.clone(),
                display_name: Some(
                    t!(
                        "agent_runtime.message.sender.user",
                        locale = context.locale.as_str()
                    )
                    .into_owned(),
                ),
                avatar_url: None,
            }
        };
        let provenance_source = if runtime_input.is_some() {
            source.to_owned()
        } else if context.message_sender_override.is_some() {
            "AssistantAction".to_owned()
        } else {
            source.to_owned()
        };
        request.message_provenance = Some(fw::MessageProvenance {
            sender,
            source: Some(provenance_source),
            correlation: runtime_input.and_then(|input| input.input_metadata.clone()),
        });
        let agent_code = context
            .agent_code
            .clone()
            .unwrap_or_else(|| "main-agent".into());
        request.assistant_provenance = Some(fw::MessageProvenance {
            sender: fw::MessageSender {
                kind: if context.uses_platform_agent_definition()
                    && context
                        .collaboration_owner
                        .as_ref()
                        .is_some_and(|owner| owner.kind == "ASSISTANT")
                {
                    "ASSISTANT"
                } else {
                    "AGENT"
                }
                .into(),
                id: Some(agent_code.clone()),
                display_name: Some(agent_code),
                avatar_url: None,
            },
            source: Some("AgentResponse".into()),
            correlation: None,
        });
        // Only Ask permissions are auto-approved; No remains enforced by both policies.
        if context.tool_execution_mode == crate::domain::agent::ToolExecutionMode::AutoApprove {
            request
                .extensions
                .insert(tron_harness_capability::TronToolAutoApproval);
        }
        if context.tool_execution_mode == crate::domain::agent::ToolExecutionMode::Plan {
            request
                .extensions
                .insert(tron_harness_capability::TronPlanMode);
        }
        if let Some(prompts) = self.0.prompt_service.get() {
            let mut keys = vec![
                "agent.goal-judge",
                "memory.context-summary",
                "skills.guidance",
                "a2ui.guidance",
                "agent.directory-guidance",
            ];
            if context.is_owning_assistant() {
                keys.extend_from_slice(
                    super::super::assistant_context::AssistantGuidance::prompt_keys(),
                );
            }
            if context.tool_execution_mode == crate::domain::agent::ToolExecutionMode::Plan {
                // Plan behavior and the `plan.md` document format are managed
                // developer prompts (PromptService), so edits and disablement in
                // prompt management apply to the next plan-mode run.
                keys.extend_from_slice(&["agent.plan-mode-guidance", "agent.plan-format"]);
            }
            if context
                .short_term_memory
                .as_ref()
                .is_some_and(|memory| memory.todo_enabled)
            {
                keys.push("agent.todo-guidance");
            }
            let user_language = match crate::shared::locale::SupportedLocale::from_request(
                Some(context.locale.as_str()),
            ) {
                crate::shared::locale::SupportedLocale::ZhCn => "Simplified Chinese",
                crate::shared::locale::SupportedLocale::EnUs => "English",
            };
            let runtime_values = std::collections::HashMap::from([(
                crate::domain::prompt::PromptRuntimeProvider::ChatUserLanguage,
                serde_json::Value::String(user_language.to_string()),
            )]);
            let resolved = prompts
                .runtime_prompt_texts(&keys, &runtime_values)
                .map_err(|error| {
                    AgentError::InvalidConfiguration(format!(
                        "managed developer prompts could not be resolved: {error}"
                    ))
                })?;
            request
                .extensions
                .insert(fw::ManagedDeveloperPrompts(resolved));
        }
        if let Some(capabilities) = a2ui_options {
            request
                .extensions
                .insert(eliteforge_agent_official_plugin_a2ui::A2uiRunOptions {
                    capabilities,
                    owner_agent_id: context
                        .agent_code
                        .clone()
                        .unwrap_or_else(|| "main-agent".into()),
                });
        }
        super::file_coordination::attach(&context, &session, &mut request);
        request.run_id = Some(fw::RunId::parse_str(&context.run_code).map_err(|e| {
            AgentError::InvalidConfiguration(format!("invalid native run identity: {e}"))
        })?);
        let framework = self.framework().await.map_err(map_error)?;
        request.goal_id = framework
            .goals()
            .map_err(map_error)?
            .active(&session)
            .await
            .map_err(|e| map_error(e.into()))?
            .map(|g| g.id);
        if request.goal_id.is_some() {
            request.extensions.insert(fw::NonInteractive);
        }
        self.shared_database()
            .await
            .map_err(|e| map_error(e.into()))?
            .transaction(async {
                host_interactions::apply_answers(
                    self,
                    &context,
                    &agent,
                    &session,
                    &answers,
                    &mut request,
                )
                .await
                .map_err(|e| fw::StateError::Backend(e.to_string()))
            })
            .await
            .map_err(|e| map_error(e.into()))?;
        request.limits.max_steps = super::runtime_count_limit(context.limits.max_steps);
        request.limits.max_tool_calls = super::runtime_count_limit(context.limits.max_tool_calls);
        request.limits.tool_batch_budget_policy = fw::ToolBatchBudgetPolicy::ExecuteAvailable;
        request.limits.max_parallel_tools = context.limits.max_parallel_tool_calls.max(1) as usize;
        request.limits.max_context_messages = context.messages.len().max(256).saturating_add(
            request
                .limits
                .max_steps
                .saturating_add(request.limits.max_tool_calls.saturating_mul(2)),
        );
        request.limits.max_context_tokens =
            context.model.context_window_tokens.unwrap_or(128_000) as usize;
        request.limits.max_model_output_tokens = context
            .model
            .max_tokens
            .filter(|value| *value > 0)
            .unwrap_or_else(|| self.invocation_config().default_output_tokens);
        // Context capacity is not a cumulative usage quota. Tron does not
        // configure a run-wide token ceiling.
        request.limits.max_total_tokens = fw::RunLimits::UNLIMITED_TOKENS;
        request.limits.run_timeout =
            Duration::from_secs(self.invocation_config().agent_run_timeout_seconds);
        request.limits.model_timeout = request.limits.run_timeout;
        request.limits.max_model_retries = if context.auto_model_route.is_some() {
            2
        } else {
            context.model.max_retries.unwrap_or(0).min(3) as usize
        };
        request.limits.max_model_calls_per_step =
            Some((request.limits.max_model_retries + 1).max(3));
        self.attach_tool_policy(&mut request, &context.locale);
        request.limits.max_overflow_recoveries = harness.framework_overflow_limit();
        request.generation.temperature = context.model.temperature;
        request.generation.top_p = context.model.top_p;
        request.generation.max_output_tokens = context.model.max_tokens.filter(|value| *value > 0);
        let run_state = HostRunState::new(context.clone());
        let state = Arc::new(Mutex::new(run_state));
        request
            .extensions
            .insert(fw::ToolResultProcessorService(Arc::new(ToolAudit)));
        if let Some(user) = context.user_code.as_ref() {
            request.extensions.insert(
                eliteforge_agent_official_plugin_tools_local::SudoPasswordProviderService(
                    Arc::new(super::host_sudo::HostSudoInput {
                        host: Arc::downgrade(&self.0),
                        session: session.clone(),
                        user: user.clone(),
                    }),
                ),
            );
        }
        request.extensions.insert(
            eliteforge_agent_official_plugin_tools_local::CommandProgressSinkService(Arc::new(
                super::super::tools::CommandProgress {
                    harness: harness.clone(),
                    context: context.clone(),
                },
            )),
        );
        self.attach_skill_access(&context, &mut request)
            .map_err(map_error)?;
        // Framework-pack bindings (bash/fs/search/terminal, collaboration,
        // skills, a2ui, remote plugins) are minted inside the packs, so the
        // host publishes this run's authorized taxonomy here instead of
        // labelling each pack binding individually.
        request
            .extensions
            .insert(super::super::tools::tool_group_labels(&context));
        // Resolve the Agent's selected native-exposure scheme (or the global
        // default). The allowlist does not add authority; policy and the
        // effective catalog still decide which IDs are present.
        let mut native_ids = match self.0.agent_management.get() {
            Some(management) => management
                .native_tool_ids_for_agent(
                    context.workspace_code.as_str(),
                    context.agent_code.as_deref().unwrap_or("main-agent"),
                )
                .map(super::super::tools::native_ids_from_scheme)
                .unwrap_or_else(|_| super::super::tools::default_native_tool_ids()),
            None => super::super::tools::default_native_tool_ids(),
        };
        if plan_session_code.is_some()
            && context.tool_execution_mode == crate::domain::agent::ToolExecutionMode::Plan
        {
            // Expose `save_plan` directly beside the gateway for this plan-mode
            // root run, like the other native command tools. The whitelist only
            // selects an already admitted binding; it never grants authority.
            // The global native-exposure scheme is left unchanged.
            native_ids.push(tron_harness_capability::session_plan::TOOL_ID.to_owned());
        }
        request
            .extensions
            .insert(super::super::tools::native_tool_whitelist(native_ids));
        self.attach_memory_backend(&context, &mut request.extensions);
        let summaries = self.summary_store().await.map_err(map_error)?;
        request.extensions.insert(HostExecution {
            harness: harness.clone(),
            state: state.clone(),
            summaries,
            sink,
        });
        let host_execution =
            HostExecution::from_extensions(&request.extensions).map_err(map_error)?;
        // Capability packs resolve `Arc<dyn ExternalAccountBroker>` from the
        // run extensions to list accounts and lease short-lived tokens.
        self.attach_external_account_broker(&context, &mut request.extensions);
        // Declarative `http_tools` and WASM `host.http` variable credentials
        // resolve through this run-scoped provider (takes precedence over the
        // factory default); it only exposes variables already resolved for
        // this run's execution workspace.
        if let Some(provider) = self.http_variable_provider() {
            request.extensions.insert(provider);
        }
        tron_harness_capability::TronRunScope {
            platform_scope: context.is_platform_assistant(),
            user_code: context.user_code.clone().unwrap_or_else(|| "system".into()),
            workspace_code: context.workspace_code.clone(),
            session_code: session.clone(),
            run_code: context.run_code.clone(),
            task_code: context.execution_scope.task_code.clone(),
            agent_code: context.agent_code.clone().or_else(|| {
                context
                    .short_term_memory
                    .as_ref()
                    .and_then(|memory| memory.agent_code.clone())
            }),
        }
        .attach(&mut request)
        .map_err(map_error)?;
        if let Some(workspace_root) = artifact_root.clone() {
            request
                .extensions
                .insert(tron_harness_capability::ArtifactsRunOptions {
                    workspace_root,
                    collector: artifact_collector.clone(),
                });
        }
        if let Some(session_code) = plan_session_code
            && context.tool_execution_mode == crate::domain::agent::ToolExecutionMode::Plan
        {
            // Trusted per-run lease gate: only a root session run in plan mode
            // may lease `save_plan`. The store owns the `.tron/plan.md` write and
            // metadata upsert; the capability pack never touches disk or SQLite.
            request
                .extensions
                .insert(tron_harness_capability::SessionPlanRunOptions {
                    session_code: session_code.to_owned(),
                    store: Arc::new(HostSessionPlanStore { host: self.clone() }),
                });
        }
        if let Some(session_code) = plan_session_code {
            // The context contributor reads this snapshot for both plan and
            // execution runs, so an approved plan stays in context after the
            // session leaves plan mode. A missing/unreadable plan never blocks
            // the run; the contributor simply sees no snapshot.
            match crate::application::chat::load_session_plan_for_host(self, session_code).await {
                Ok(Some(document)) => {
                    request
                        .extensions
                        .insert(crate::domain::chat::SessionPlanContextData {
                            metadata: document.metadata,
                            content: document.content,
                        });
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(
                        %error,
                        session_code,
                        "session plan snapshot could not be loaded for context"
                    );
                }
            }
        }
        super::super::tools::attach_artifact_runtime(self, &context, &mut request.extensions)
            .await
            .map_err(map_error)?;
        super::super::tools::attach_workspace_file_access(self, &mut request.extensions);
        if let Some(resources) = &self.0.resources {
            request.extensions.insert(
                eliteforge_agent_official_plugin_tools_local::CommandOutputCaptureService(
                    Arc::new(CommandCapture(resources.clone())),
                ),
            );
            request
                .extensions
                .insert(FileReferenceReaderService(Arc::new(AttachmentReader(
                    resources.clone(),
                ))));
        }
        let command_completions =
            eliteforge_agent_official_plugin_tools_local::CommandCompletions::new(&session);
        self.register_command_completions(&session, command_completions.clone());
        request.extensions.insert(command_completions);
        let host_steering = Arc::new(HostSteering::new(
            steering.clone(),
            Some(host_execution),
            context.locale.clone(),
        ));
        request
            .extensions
            .insert(fw::LiveInputSourceService(host_steering.clone()));
        if steering.is_some() {
            request
                .extensions
                .insert(fw::NativeSteerChannelService(host_steering));
        }
        // Run-scoped native WebSocket pooling: every model turn in this run
        // shares the pool through extensions, and dropping the run extensions
        // releases its idle sockets without a lifecycle hook or race.
        request.extensions.insert(
            eliteforge_agent_official_plugin_model_http::ResponsesWebSocketScope(
                context.run_code.clone(),
            ),
        );
        request.extensions.insert(
            eliteforge_agent_official_plugin_model_http::ResponsesWebSocketPoolService(
                eliteforge_agent_official_plugin_model_http::ResponsesWebSocketPool::new(),
            ),
        );
        if let Some(control) = steering {
            request
                .extensions
                .insert(fw::ContextCompactionObserverBinding(Arc::new(control)));
        }
        collaboration::attach(self, &context, &mut request);
        harness
            .framework_model_scope(&context)?
            .attach(&mut request);
        self.ensure_open()
            .map_err(AgentError::InvalidConfiguration)?;
        let telemetry = self
            .telemetry()
            .await
            .map_err(|_| AgentError::InvalidConfiguration("telemetry unavailable".into()))?;
        let trace_guard = telemetry
            .begin(&context, &mut request)
            .map_err(|_| AgentError::InvalidConfiguration("trace registration failed".into()))?;
        let result = if let Some(parent) = eliteforge_agent_framework::current_continuation_parent()
        {
            let started = agent
                .start_continuation_with_output_owned::<
                    eliteforge_agent_official_plugin_agui::AgUiStream,
                >(request, &parent)
                .await;
            drop(admission);
            match started {
                Ok((handle, stream)) => {
                    self.wait_native_child(
                        agent.clone(),
                        handle,
                        stream,
                        &context,
                        registration.clone(),
                        trace_guard.trace_id(),
                    )
                    .await
                }
                Err(error) => Err(error),
            }
        } else {
            let started = agent
                .start_with_output::<eliteforge_agent_official_plugin_agui::AgUiStream>(request);
            drop(admission);
            match started {
                Ok((handle, stream)) => {
                    self.wait_native(
                        agent.clone(),
                        handle,
                        stream,
                        &context,
                        registration.clone(),
                        trace_guard.trace_id(),
                    )
                    .await
                }
                Err(error) => Err(error),
            }
        };
        trace_guard.finish(&result);
        drop(trace_guard);
        let final_message_ids = match result
            .as_ref()
            .ok()
            .filter(|result| result.status == fw::RunStatus::Completed)
            .and_then(|_| fw::RunId::parse_str(&registration.run_id()).ok())
        {
            Some(run_id) => match self
                .framework()
                .await
                .and_then(|framework| framework.history())
                .map_err(map_error)
            {
                Ok(history) => history
                    .run_records(run_id)
                    .await
                    .map(|records| final_message_ids(&records))
                    .unwrap_or_default(),
                Err(error) => {
                    tracing::debug!(%error, "final answer identities are unavailable");
                    Vec::new()
                }
            },
            None => Vec::new(),
        };
        let state = state.lock().await;
        let failure = match &result {
            Err(error) => Some(match error.primary() {
                fw::AgentError::SessionBusy(_) | fw::AgentError::Cancelled => map_error_ref(error),
                fw::AgentError::State(fw::StateError::Busy)
                    if runtime_input
                        .is_some_and(|input| input.input_kind == "ASSISTANT_MEMORY_BATCH")
                        && !matches!(error, fw::AgentError::WithCleanup { .. }) =>
                {
                    AgentError::SessionBusy(session.clone())
                }
                _ if matches!(error, fw::AgentError::WithCleanup { .. }) => map_error_ref(error),
                _ => state.error.clone().unwrap_or_else(|| map_error_ref(error)),
            }),
            _ => None,
        };
        if let Some(error) = failure {
            lifecycle.finish(&state.context, &Err(fw::AgentError::Run(error.to_string())))?;
            return Err(error);
        }
        lifecycle.finish(&state.context, &result)?;
        let result = result.map_err(map_error)?;
        let output = result.output.clone();
        Ok(AgentRunResult {
            run_code: context.run_code,
            conversation_code: context.conversation_code,
            workspace_code: context.workspace_code,
            final_output: output,
            final_message_ids,
            step_count: result.steps as u32,
            token_usage: state.usage,
            effective_model: Some(state.context.model.clone()),
            latest_request_estimate: state.estimate.clone(),
            latest_usage_audit: state.audit.clone(),
            system_agent_session_id: state.context.system_agent_session_id.clone(),
            observations: state.context.observations.clone(),
            native: Some(host_control::native_outcome(
                registration.run_id(),
                &result,
            )?),
            sdk_execution: Some(host_snapshot::product_snapshot(
                registration.snapshot(&result).map_err(map_error)?,
            )?),
            artifact_records: artifact_collector
                .snapshot()
                .into_iter()
                .map(|record| crate::domain::chat::ArtifactRecord {
                    id: record.id,
                    display: record.display,
                    description: record.description,
                    media_type: record.media_type,
                    byte_size: record.byte_size.unwrap_or(record.fingerprint.size),
                    source: crate::domain::chat::ArtifactLocation {
                        kind: record.source.kind,
                        root: record.source.root,
                        relative_path: record.source.relative_path,
                    },
                    fingerprint: crate::domain::chat::ArtifactFingerprint {
                        size: record.fingerprint.size,
                        modified_at_ns: record.fingerprint.modified_at_ns,
                    },
                })
                .collect(),
        })
    }
}

/// Session code of a root chat-session run, if this run is one.
///
/// A root run either has no collaboration owner, or is the owning assistant
/// session whose conversation is its owner's origin session. Collaboration
/// threads and subagents carry a child conversation id (and usually an owner
/// with a different origin), so they never own the session plan.
fn session_plan_root_session_code(context: &AgentRunContext) -> Option<&str> {
    let session_code = context.conversation_code.as_deref()?.trim();
    if session_code.is_empty() {
        return None;
    }
    match context.collaboration_owner.as_ref() {
        None => Some(session_code),
        Some(owner)
            if context.is_owning_assistant()
                && owner.origin_session_code.as_deref() == Some(session_code) =>
        {
            Some(session_code)
        }
        Some(_) => None,
    }
}

/// Host persistence callback for `save_plan`: the session plan service owns
/// path resolution, atomic `.tron/plan.md` writes and metadata upserts.
struct HostSessionPlanStore {
    host: FrameworkHost,
}

#[async_trait::async_trait]
impl tron_harness_capability::session_plan::SessionPlanStore for HostSessionPlanStore {
    async fn save_plan(
        &self,
        session_code: &str,
        run_code: &str,
        title: String,
        summary: Option<String>,
        content: String,
    ) -> Result<tron_harness_capability::session_plan::SavedSessionPlanNotice, String> {
        let metadata = crate::application::chat::save_session_plan_for_host(
            &self.host,
            session_code,
            crate::domain::chat::SaveSessionPlanInput {
                title,
                summary,
                content,
                run_code: Some(run_code.to_owned()),
            },
        )
        .await
        .map_err(|error| error.to_string())?;
        Ok(
            tron_harness_capability::session_plan::SavedSessionPlanNotice {
                plan_id: metadata.plan_id,
                session_code: metadata.session_code,
                title: metadata.title,
                summary: metadata.summary,
                status: "DRAFT".into(),
                revision: metadata.revision,
                byte_size: metadata.byte_size,
                updated_at: metadata.updated_at,
            },
        )
    }
}

/// Ids of the final answer segments of a run's newest completed model step.
fn final_message_ids(records: &fw::RunRecords) -> Vec<String> {
    let Some(step) = records
        .steps
        .iter()
        .rev()
        .find(|step| step.status == fw::HistoryStatus::Completed)
    else {
        return Vec::new();
    };
    let mut messages: Vec<&fw::HistoryMessage> = records
        .messages
        .iter()
        .map(|message| &message.history)
        .filter(|message| {
            message.step_id.as_deref() == Some(step.id.as_str())
                && message.status != fw::HistoryStatus::Interrupted
                && message.output_index.is_some()
                && message
                    .content
                    .iter()
                    .any(|block| matches!(block, fw::HistoryContentBlock::Text { text } if !text.trim().is_empty()))
        })
        .collect();
    messages.sort_by_key(|message| message.output_index);
    let explicit = messages
        .iter()
        .any(|message| message.phase.as_deref() == Some("final_answer"));
    messages
        .into_iter()
        .filter(|message| {
            message.phase.as_deref() == Some("final_answer")
                || (!explicit && message.phase.is_none())
        })
        .map(|message| message.id.clone())
        .collect()
}
