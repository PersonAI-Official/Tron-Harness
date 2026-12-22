//! ReAct, External and Continuation agents select the same Framework environment.
use super::*;
impl FrameworkHost {
    pub(super) async fn build_driver(&self, external: bool) -> Result<Agent, fw::AgentError> {
        let framework = self.framework().await?;
        let packs = self.capability_packs();
        let implementations = self.implementation_state();
        let selected = self.selected_implementation_state();
        let mut selection = self
            .main_selection(&framework, &packs, &implementations, &selected)
            .map_err(fw::AgentError::InvalidConfiguration)?;
        selection.agent_loop = Some(
            if external {
                "framework.loop"
            } else {
                "tron.continuation-loop"
            }
            .into(),
        );
        // These loops delegate execution and never invoke the Framework tool pipeline.
        selection.skills_from_host = false;
        selection.skills = Some(vec![]);
        selection.tool_policies = Some(vec![]);
        selection.tool_providers = Some(vec![]);
        selection.context_assembler = Some("tron.driver.context".into());
        framework.agent(selection).build().await
    }
}
