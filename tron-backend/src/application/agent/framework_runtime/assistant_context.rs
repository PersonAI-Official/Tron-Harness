//! Live platform identity and PersonAI instructions, assembled through the shared layout.
use crate::{
    application::assistant::AssistantService,
    domain::agent::AgentRunContext,
};
use eliteforge_agent_core as fw;
use serde_json::json;
use tron_i18n::t;

pub(super) struct AssistantContributor {
    pub service: Option<AssistantService>,
    pub context: AgentRunContext,
    pub id: &'static str,
}

#[async_trait::async_trait]
impl fw::ContextContributor for AssistantContributor {
    fn layout_metadata(&self) -> fw::ContextBlockMetadata {
        crate::application::short_term_memory::native_context_block_metadata(self.block_id())
            .expect("native PersonAI context metadata")
    }
    fn block_id(&self) -> &str {
        self.id
    }

    async fn contribute(
        &self,
        input: &fw::ContextInput<'_>,
    ) -> Result<fw::ContextBlock, fw::AgentError> {
        input.run.check_cancelled()?;
        let ctx = &self.context;
        let code = ctx.agent_code.as_deref().unwrap_or("agent");
        let own = ctx.is_owning_assistant();
        if self.id != "runtime_identity" {
            return Ok(fw::ContextBlock {
                id: self.id.into(),
                messages: Vec::new(),
                trust: fw::ContextTrust::Data,
                source_version: None,
            });
        }
        let soul = if own {
            Some(
                self.service
                    .as_ref()
                    .ok_or_else(|| {
                        fw::AgentError::Run(
                            t!(
                                "agent_runtime.assistant.identity_service_unavailable",
                                locale = tron_harness_capability::run_locale(input.run)
                            )
                            .into_owned(),
                        )
                    })?
                    .soul(code)
                    .map_err(|error| fw::AgentError::Run(error.to_string()))?,
            )
        } else {
            None
        };
        let name = if let Some(soul) = &soul {
            soul.name.clone()
        } else {
            self.service
                .as_ref()
                .and_then(|service| service.runtime_name(code, &ctx.workspace_code))
                .unwrap_or_else(|| code.into())
        };
        let data = json!({
            "identity": {
                "agentCode": code,
                "name": name,
                "nameConfirmed": soul.as_ref().is_none_or(|value| value.name_confirmed),
                "soulState": soul.as_ref().map(|value| value.state),
                "kind": if own { "Assistant" } else { "Agent" },
            },
            "currentSoul": soul.as_ref().map(|value| value.markdown.as_str()),
            "interfaceLanguage": ctx.locale,
        });
        let messages = vec![fw::Message::user(format!(
            "Current identity and soul data: {data}"
        ))];
        Ok(fw::ContextBlock {
            id: self.id.into(),
            messages,
            trust: fw::ContextTrust::Data,
            source_version: None,
        })
    }
}

pub(super) struct AssistantGuidance {
    pub locale: String,
}
impl AssistantGuidance {
    pub(super) fn prompt_keys() -> &'static [&'static str] {
        &[
            "assistant.identity-guidance",
            "assistant.ui-page-context",
            "assistant.event-guidance",
            "assistant.soul-guidance",
        ]
    }
}
#[async_trait::async_trait]
impl fw::ContextContributor for AssistantGuidance {
    fn layout_metadata(&self) -> fw::ContextBlockMetadata {
        crate::application::short_term_memory::native_context_block_metadata(self.block_id())
            .expect("native PersonAI guidance metadata")
    }
    fn kind(&self) -> fw::ContextSourceKind {
        fw::ContextSourceKind::Instruction
    }
    fn block_id(&self) -> &str {
        "assistant.guidance"
    }
    async fn contribute(
        &self,
        input: &fw::ContextInput<'_>,
    ) -> Result<fw::ContextBlock, fw::AgentError> {
        let keys = Self::prompt_keys();
        let mut messages = keys
            .iter()
            .map(|key| {
                managed_guidance(input, key, &self.locale).map(|text| {
                    let text = if *key == "assistant.soul-guidance" {
                        text.replace(" task_update ", " assistant_task_update ")
                    } else {
                        text
                    };
                    fw::Message::system(text).with_instruction_origin(fw::InstructionOrigin::Plugin)
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        messages.push(
            fw::Message::system(
                t!(
                    "agent_runtime.assistant.guidance.lockstep",
                    locale = self.locale.as_str()
                )
                .into_owned(),
            )
            .with_instruction_origin(fw::InstructionOrigin::Plugin),
        );
        Ok(fw::ContextBlock::instructions(self.block_id(), messages))
    }
}

fn managed_guidance(
    input: &fw::ContextInput<'_>,
    key: &str,
    locale: &str,
) -> Result<String, fw::AgentError> {
    let fallback = crate::domain::prompt::builtin_prompt_text(key, locale).ok_or_else(|| {
        fw::AgentError::InvalidConfiguration(t!(
            "agent_runtime.assistant.prompt_missing",
            locale = locale,
            key = key
        ))
    })?;
    fw::ManagedDeveloperPrompts::resolve(input.run, key, fallback)
}
