//! Goal-owned interaction restrictions. Ordinary conversations stay interactive.
use eliteforge_agent_core as fw;

pub(crate) fn interaction_call(name: &str) -> bool {
    matches!(
        name,
        "chat_ask_user" | "ask_user" | "ask_caller" | "a2ui_request_input" | "a2ui_publish"
    )
}

pub(super) fn interaction_tool(descriptor: &fw::ToolDescriptor) -> bool {
    interaction_call(&descriptor.call_name)
        || descriptor.id == "agent.ask_caller"
        || eliteforge_agent_official_plugin_a2ui::is_a2ui_tool(descriptor)
}

pub(crate) fn guidance() -> Result<&'static str, fw::AgentError> {
    crate::domain::prompt::builtin_prompt_text("agent.goal-autonomy").ok_or_else(|| {
        fw::AgentError::InvalidConfiguration("goal autonomy guidance is missing".into())
    })
}

pub(crate) fn attach_judge(request: &mut fw::RunRequest) -> Result<(), fw::AgentError> {
    let judge =
        crate::domain::prompt::builtin_prompt_text("agent.goal-judge").ok_or_else(|| {
            fw::AgentError::InvalidConfiguration("goal judge guidance is missing".into())
        })?;
    let user_language = match crate::shared::locale::SupportedLocale::from_request(None) {
        crate::shared::locale::SupportedLocale::ZhCn => "Simplified Chinese",
        crate::shared::locale::SupportedLocale::EnUs => "English",
    };
    let judge = judge.replace("{{user_language}}", user_language);
    request.extensions.insert(fw::NonInteractive);
    request.extensions.insert(fw::ManagedDeveloperPrompts(
        std::collections::BTreeMap::from([(
            "agent.goal-judge".into(),
            format!("{judge}\n\n{}", guidance()?),
        )]),
    ));
    Ok(())
}
