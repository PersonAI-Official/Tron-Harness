use super::service::{ChatSendError, ChatService, GoalContinuationResult, paused_run_presentation};
use crate::{
    application::{
        agent::{
            AgentInvocationCommand, AgentInvocationError, AgentInvocationResult,
            AgentInvocationService,
        },
        short_term_memory::{GoalSessionCommand, ShortTermMemoryService},
    },
    domain::{
        agent::{AgentModelConfig, EffectiveTool},
        chat::{
            ChatMessage, ChatMessageChannel, ChatMessageRole, ChatSession, ChatUserInputRequest,
        },
    },
    shared::time::current_timestamp,
};
use eliteforge_agent_framework::{self as fw, ContinuationPolicy};
use eliteforge_agent_official_plugin_goal::{
    GoalEvidence, GoalFrameworkExt, GoalPolicy, ModelGoalPolicy,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
impl ChatService {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_goal_continuations(
        &self,
        session_code: &str,
        session: &ChatSession,
        effective_agent_code: &str,
        task_code: Option<String>,
        system_model_id: Option<String>,
        resolved_model: AgentModelConfig,
        tools: Vec<EffectiveTool>,
        user_code: Option<String>,
        locale: Option<String>,
        agent: AgentInvocationService,
        memory: ShortTermMemoryService,
        last_run: AgentInvocationResult,
        runtime_session_id: Option<String>,
        supports_user_input_requests: bool,
    ) -> Result<GoalContinuationResult, ChatSendError> {
        let initial_status = continuation_status(&last_run);
        if matches!(
            initial_status,
            fw::RunStatus::StepLimit | fw::RunStatus::ToolCallLimit
        ) {
            pause_goal(&memory, session_code)?;
            return Ok(empty_result());
        }
        if initial_status == fw::RunStatus::AwaitingInput {
            return Ok(empty_result());
        }
        let active = memory.get_active_goal(session_code).map_err(memory_error)?;
        if !active
            .as_ref()
            .is_some_and(|view| view.goal.status == "ACTIVE")
        {
            return Ok(empty_result());
        }
        // An execution without native conservative observations cannot safely
        // receive a fresh automatic allowance. A manual goal resume remains a
        // separate user admission through the existing product protocol.
        let Some(observation) = last_run.sdk_execution.clone() else {
            tracing::warn!(session_code, run_code = %last_run.run_code, "goal evaluation skipped: execution snapshot missing");
            pause_goal(&memory, session_code)?;
            return Ok(empty_result());
        };
        let initial_execution: fw::RunExecutionSnapshot = match observation.try_into() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                tracing::warn!(session_code, run_code = %last_run.run_code, ?error, "goal evaluation skipped: invalid execution snapshot");
                pause_goal(&memory, session_code)?;
                return Ok(empty_result());
            }
        };
        let previous_run = last_run.run_code.clone();
        let adapter = last_run.runtime_adapter_key.clone();
        let policy = Arc::new(GoalHarness {
            chat: self.clone(),
            session_code: session_code.into(),
            session: session.clone(),
            effective_agent_code: effective_agent_code.into(),
            task_code,
            system_model_id,
            resolved_model,
            tools,
            user_code,
            locale,
            agent: agent.clone(),
            memory,
            supports_user_input_requests,
            state: tokio::sync::Mutex::new(GoalState {
                last_run,
                runtime_session_id,
                messages: vec![],
                user_input_request: None,
            }),
            failure: Mutex::new(None),
        });
        // Existing goals created before unlimited rounds were introduced can
        // still contain a finite limit. Clear it before the next judgement.
        if let Some(view) = active.as_ref().filter(|view| view.goal.max_runs != 0) {
            let framework = policy.memory.framework().await.map_err(memory_error)?;
            let goals = framework.goals().map_err(memory_error)?;
            let mut goal = goals
                .get(&view.goal.goal_code)
                .await
                .map_err(memory_error)?;
            let revision = goal.revision;
            goal.max_runs = 0;
            goals.update(goal, revision).await.map_err(memory_error)?;
        }
        let max_rounds = 0;
        let mut request = fw::RunRequest::new(session_code, "");
        if let Some(locale) = policy.locale.as_deref() {
            request = request.with_locale(locale);
        }
        request.goal_id = active.map(|view| view.goal.goal_code);
        if adapter != "REACT" {
            agent.attach_external_goal_judge(
                &mut request,
                AgentInvocationCommand {
                    run_code: None,
                    prompt: Some("Evaluate goal progress".into()),
                    workspace_code: Some(session.workspace_code.clone()),
                    conversation_code: Some(session_code.into()),
                    agent_code: Some(effective_agent_code.into()),
                    system_agent_session_id: None,
                    execution_scope_override: self.invocation_execution_scope(&session, None, true)
                        .map_err(ChatSendError::Chat)?,
                    task_code: policy.task_code.clone(),
                    model: Some(policy.resolved_model.clone()),
                    system_model_id: policy.system_model_id.clone(),
                    limits: None, tools: vec![], attachments: vec![], page_context: None,
                    supports_user_input_requests: false,
                    transcript_input_kind: None, transcript_input_metadata: None,
                },
                policy.user_code.clone(), policy.locale.clone(),
            ).await.map_err(ChatSendError::Agent)?;
        }
        crate::application::agent::framework_runtime::goal_autonomy::attach_judge(&mut request)
            .map_err(memory_error)?;
        // Each admitted user run gets its own journal. Reusing the session-wide
        // scope would replay a completed driver when a goal is updated/resumed.
        request.execution_scope = Some(format!("goal-driver/{previous_run}"));
        let continuation = fw::ContinuationRequest {
            policy: policy.clone(),
            initial_state: json!({"runCode":previous_run}),
            initial_execution,
            max_rounds,
        };
        if let Err(error) = continuation.attach(&mut request) {
            tracing::warn!(session_code, run_code = %previous_run, %error, "goal evaluation skipped: continuation admission failed");
            pause_goal(&policy.memory, session_code)?;
            return Ok(empty_result());
        }
        let outcome = agent
            .run_goal_driver(
                request,
                session_code,
                &previous_run,
                &adapter,
                &policy.resolved_model,
            )
            .await;
        if let Err(error) = outcome {
            if let Some(business) = policy
                .failure
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                return Err(business);
            }
            return Err(ChatSendError::Agent(error));
        }
        let mut state = policy.state.lock().await;
        Ok(GoalContinuationResult {
            messages: std::mem::take(&mut state.messages),
            user_input_request: state.user_input_request.take(),
            final_run: Some(state.last_run.clone()),
        })
    }
}
fn continuation_status(run: &AgentInvocationResult) -> fw::RunStatus {
    if let Some(native) = &run.native {
        use crate::domain::agent::AgentNativeRunStatus as Status;
        return match native.status {
            Status::Completed => fw::RunStatus::Completed,
            Status::AwaitingInput => fw::RunStatus::AwaitingInput,
            Status::StepLimit => fw::RunStatus::StepLimit,
            Status::ToolCallLimit => fw::RunStatus::ToolCallLimit,
        };
    }
    match run.status {
        "AWAITING_USER_INPUT" => fw::RunStatus::AwaitingInput,
        "STEP_LIMIT" => fw::RunStatus::StepLimit,
        "TOOL_CALL_LIMIT" => fw::RunStatus::ToolCallLimit,
        _ => fw::RunStatus::Completed,
    }
}
fn empty_result() -> GoalContinuationResult {
    GoalContinuationResult {
        messages: vec![],
        user_input_request: None,
        final_run: None,
    }
}
fn memory_error(error: impl std::fmt::Display) -> ChatSendError {
    ChatSendError::Agent(AgentInvocationError::RuntimeFailed(error.to_string()))
}
fn pause_goal(memory: &ShortTermMemoryService, session: &str) -> Result<(), ChatSendError> {
    if let Some(active) = memory.get_active_goal(session).map_err(memory_error)? {
        if active.goal.status == "ACTIVE" {
            memory
                .pause_goal(GoalSessionCommand {
                    session_code: session.into(),
                    goal_code: Some(active.goal.goal_code),
                })
                .map_err(memory_error)?;
        }
    }
    Ok(())
}
struct GoalState {
    last_run: AgentInvocationResult,
    runtime_session_id: Option<String>,
    messages: Vec<ChatMessage>,
    user_input_request: Option<ChatUserInputRequest>,
}
struct GoalHarness {
    chat: ChatService,
    session_code: String,
    session: ChatSession,
    effective_agent_code: String,
    task_code: Option<String>,
    system_model_id: Option<String>,
    resolved_model: AgentModelConfig,
    tools: Vec<EffectiveTool>,
    user_code: Option<String>,
    locale: Option<String>,
    agent: AgentInvocationService,
    memory: ShortTermMemoryService,
    supports_user_input_requests: bool,
    state: tokio::sync::Mutex<GoalState>,
    failure: Mutex<Option<ChatSendError>>,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct GoalContinuationPlan {
    prompt: String,
    goal_code: String,
    verdict: String,
}
impl GoalHarness {
    fn native<T>(&self, outcome: Result<T, ChatSendError>) -> Result<T, fw::AgentError> {
        outcome.map_err(|error| {
            let stopped = matches!(
                &error,
                ChatSendError::Agent(AgentInvocationError::RunStopped)
            );
            let detail = format!("{error:?}");
            *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
            if stopped {
                fw::AgentError::Cancelled
            } else {
                fw::AgentError::Run(detail)
            }
        })
    }
    async fn evaluate_goal(
        &self,
        parent: &fw::RunContext,
    ) -> Result<fw::ContinuationDecision, ChatSendError> {
        self.agent
            .ensure_continuation_active(&self.session_code, parent)
            .map_err(ChatSendError::Agent)?;
        let last_run = self.state.lock().await.last_run.clone();
        let framework = self.memory.framework().await.map_err(memory_error)?;
        let goals = framework.goals().map_err(memory_error)?;
        for _ in 0..3 {
            let Some(goal) = goals
                .active(&self.session_code)
                .await
                .map_err(memory_error)?
            else {
                return Ok(fw::ContinuationDecision::Complete);
            };
            if goal.status != fw::GoalStatus::Active {
                return Ok(fw::ContinuationDecision::Complete);
            }
            let run = fw::RunId::parse_str(&last_run.run_code).map_err(memory_error)?;
            let evidence = GoalEvidence {
                goal: goal.clone(),
                run_id: run,
                output: last_run.final_output.clone().into(),
                steps: last_run.step_count as usize,
            };
            let judgement = ModelGoalPolicy::default().evaluate(&evidence, parent).await;
            let decision = match judgement {
                Ok(mut decision) => {
                    // Older/custom judge output must never reopen a human-input gate.
                    if decision.verdict == fw::GoalVerdict::NeedsUserInput {
                        let pending = decision.required_input.take()
                            .unwrap_or_else(|| decision.reason.clone());
                        let locale = self.locale.as_deref().unwrap_or("zh-CN");
                        decision.verdict = fw::GoalVerdict::Continue;
                        decision.next_input = Some(format!("{}\n\n{}\n\n{pending}",
                            crate::application::agent::framework_runtime::goal_autonomy::guidance()
                                .map_err(memory_error)?,
                            goal.objective,
                        ));
                        decision.reason = tron_i18n::t!(
                            "tron.chat.goal_autonomous_decision", locale = locale,
                        ).into_owned();
                    }
                    decision.required_input = None;
                    decision
                },
                Err(error) if matches!(error.primary(), fw::AgentError::Cancelled) => {
                    return Err(ChatSendError::Agent(AgentInvocationError::RunStopped));
                }
                Err(error) => {
                    goals
                        .judgement_failed(&goal.id, goal.revision, error.to_string())
                        .await
                        .map_err(memory_error)?;
                    continue;
                }
            };
            let applied = match goals.decide(&goal.id, goal.revision, run, decision).await {
                Ok(goal) => goal,
                Err(fw::StateError::Invalid(reason)) => {
                    goals
                        .judgement_failed(&goal.id, goal.revision, reason)
                        .await
                        .map_err(memory_error)?;
                    continue;
                }
                Err(fw::StateError::Conflict) => return Ok(fw::ContinuationDecision::Complete),
                Err(error) => return Err(memory_error(error)),
            };
            if applied.status != fw::GoalStatus::Active {
                return Ok(fw::ContinuationDecision::Complete);
            }
            let decision = applied
                .last_decision
                .ok_or_else(|| memory_error("Framework goal decision missing"))?;
            return Ok(fw::ContinuationDecision::Continue(
                serde_json::to_value(GoalContinuationPlan {
                    prompt: decision
                        .next_input
                        .ok_or_else(|| memory_error("Framework continuation input missing"))?,
                    goal_code: applied.id,
                    verdict: format!("{:?}", decision.verdict),
                })
                .map_err(memory_error)?,
            ));
        }
        Ok(fw::ContinuationDecision::Complete)
    }

    async fn execute_goal(
        &self,
        next: Value,
        parent: &fw::RunContext,
    ) -> Result<fw::ContinuationStep, ChatSendError> {
        self.agent
            .ensure_continuation_active(&self.session_code, parent)
            .map_err(ChatSendError::Agent)?;
        let plan: GoalContinuationPlan = serde_json::from_value(next).map_err(memory_error)?;
        let mut runtime_session_id = self.state.lock().await.runtime_session_id.clone();
        let project_scope = self
            .chat
            .invocation_execution_scope(&self.session, None, true)
            .map_err(ChatSendError::Chat)?;
        let invocation = AgentInvocationCommand {
            run_code: None,
            prompt: Some(plan.prompt),
            workspace_code: Some(self.session.workspace_code.clone()),
            conversation_code: Some(self.session.session_code.clone()),
            agent_code: Some(self.effective_agent_code.clone()),
            system_agent_session_id: resolve_goal_runtime_session_id(
                runtime_session_id.clone(),
                self.session.agent_code.as_deref(),
                &self.effective_agent_code,
                self.session.system_agent_session_id.as_deref(),
            ),
            execution_scope_override: project_scope,
            task_code: self.task_code.clone(),
            model: Some(self.resolved_model.clone()),
            system_model_id: self.system_model_id.clone(),
            limits: None,
            tools: self.tools.clone(),
            attachments: Vec::new(),
            page_context: None,
            supports_user_input_requests: self.supports_user_input_requests,
            transcript_input_kind: Some("CONTINUATION".into()),
            transcript_input_metadata: Some(json!({
                "goalCode": plan.goal_code,
                "source": "GOAL_LOOP",
                "previousVerdict": plan.verdict,
                "judgeFailureFallback": false,
            })),
        };
        let run = self
            .agent
            .invoke_continuation(
                invocation,
                self.user_code.clone(),
                self.locale.clone(),
                parent,
            )
            .await
            .map_err(ChatSendError::Agent)?;
        let status = continuation_status(&run);
        let (assistant_output, raw_user_input_request) = if status == fw::RunStatus::AwaitingInput {
            paused_run_presentation(&run)?
        } else {
            (run.final_output.clone(), None)
        };
        let channel = if self.task_code.is_some() {
            ChatMessageChannel::TaskAgent
        } else {
            ChatMessageChannel::MainAgent
        };
        let assistant_message = self.chat.create_message(
            &self.session_code,
            Some(run.run_code.clone()),
            ChatMessageRole::Assistant,
            channel,
            "Assistant",
            &assistant_output,
            Vec::new(),
            run.token_usage,
        )?;
        let user_input_request = if let Some(raw) = raw_user_input_request {
            Some(self.chat.persist_user_input_request(
                &self.session_code,
                &run,
                &assistant_message,
                raw,
            )?)
        } else {
            None
        };
        let updated_at = current_timestamp();
        if let Some(next_runtime_session_id) = run.system_agent_session_id.as_deref() {
            self.chat
                .repository()
                .upsert_runtime_session(
                    &self.session_code,
                    run.runtime_adapter_key.as_str(),
                    &self.effective_agent_code,
                    next_runtime_session_id,
                    Some(run.run_code.as_str()),
                    &updated_at,
                )
                .map_err(ChatSendError::Chat)?;
            runtime_session_id = Some(next_runtime_session_id.to_string());
        }
        self.chat
            .repository()
            .update_session_run(
                &self.session_code,
                &run.run_code,
                run.status,
                Some(&self.effective_agent_code),
                run.system_agent_session_id.as_deref(),
                &updated_at,
            )
            .map_err(ChatSendError::Chat)?;

        let content = run.final_output.clone().into();
        let state_value = json!({"runCode":run.run_code});
        let mut state = self.state.lock().await;
        state.last_run = run;
        state.runtime_session_id = runtime_session_id;
        state.messages.push(assistant_message);
        state.user_input_request = user_input_request;
        Ok(fw::ContinuationStep {
            state: state_value,
            content,
            interactions: vec![],
            status,
        })
    }
}
#[async_trait::async_trait]
impl ContinuationPolicy for GoalHarness {
    fn continues_after_child_limit(&self) -> bool {
        true
    }
    async fn evaluate(
        &self,
        _: &Value,
        parent: &fw::RunContext,
    ) -> Result<fw::ContinuationDecision, fw::AgentError> {
        self.native(self.evaluate_goal(parent).await)
    }
    async fn execute(
        &self,
        next: Value,
        parent: &fw::RunContext,
    ) -> Result<fw::ContinuationStep, fw::AgentError> {
        self.native(self.execute_goal(next, parent).await)
    }
    async fn budget_exhausted(&self, _: &Value, _: &fw::RunContext) -> Result<(), fw::AgentError> {
        self.native(pause_goal(&self.memory, &self.session_code))
    }
}

fn resolve_goal_runtime_session_id(
    runtime_session_id: Option<String>,
    session_agent_code: Option<&str>,
    effective_agent_code: &str,
    legacy_session_runtime_id: Option<&str>,
) -> Option<String> {
    runtime_session_id.or_else(|| {
        (session_agent_code == Some(effective_agent_code))
            .then(|| legacy_session_runtime_id.map(str::to_owned))
            .flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::resolve_goal_runtime_session_id;

    #[test]
    fn goal_loop_never_leaks_previous_agent_session_id_across_agents() {
        assert_eq!(
            resolve_goal_runtime_session_id(None, Some("codex"), "main-agent", Some("codex-1")),
            None
        );
        assert_eq!(
            resolve_goal_runtime_session_id(None, Some("codex"), "opencode", Some("codex-1")),
            None
        );
        assert_eq!(
            resolve_goal_runtime_session_id(
                Some("opencode-2".into()),
                Some("codex"),
                "opencode",
                Some("codex-1"),
            ),
            Some("opencode-2".into())
        );
        assert_eq!(
            resolve_goal_runtime_session_id(None, Some("codex"), "codex", Some("codex-1")),
            Some("codex-1".into())
        );
    }
}
