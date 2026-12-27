use super::*;
use crate::domain::assistant_memory::{AssistantMemoryError, SkillAssignmentScope};

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssignableAgentSummary {
    pub agent_code: String,
    pub name: String,
    pub description: String,
}

impl SkillRegistryService {
    pub fn bind_capabilities(
        &self,
        resources: crate::application::capability::CapabilityResources,
    ) {
        let _ = self.capabilities.set(resources);
    }
    pub(super) fn skill_available(&self, name: &str) -> bool {
        self.capabilities.get().is_none_or(|r| {
            r.available(
                crate::application::capability::CapabilityResourceKind::Skill,
                name,
            )
        })
    }

    pub fn bind_agents(&self, agents: crate::application::agent::AgentManagementService) {
        let _ = self.agents.set(agents);
    }
    pub fn internal_agent_codes(&self) -> Result<Vec<String>, SkillError> {
        self.agents
            .get()
            .ok_or(SkillError::StorageFailure)?
            .platform_internal_agent_codes()
            .map_err(|_| SkillError::StorageFailure)
    }
    pub fn has_bound_agents(&self) -> bool {
        self.agents.get().is_some()
    }
    pub fn assignable_agent_summaries(&self) -> Result<Vec<AssignableAgentSummary>, SkillError> {
        let Some(agents) = self.agents.get() else {
            return Ok(Vec::new());
        };
        Ok(agents
            .platform_internal_agent_summaries()
            .map_err(|_| SkillError::StorageFailure)?
            .into_iter()
            .map(|(agent_code, name, description)| AssignableAgentSummary {
                agent_code,
                name,
                description,
            })
            .collect())
    }
    /// Apply target agent assignments after an approved memory skill is installed.
    pub fn apply_approved_skill_assignments(
        &self,
        name: &str,
        scope: SkillAssignmentScope,
        target_agents: &[String],
        preserve_existing: bool,
    ) -> Result<Vec<String>, AssistantMemoryError> {
        if self.agents.get().is_none() {
            return Ok(Vec::new());
        }
        let all_agents = self
            .internal_agent_codes()
            .map_err(|e| AssistantMemoryError::Installation(e.to_string()))?;
        let valid: BTreeSet<String> = all_agents.iter().cloned().collect();
        let mut selected = BTreeSet::new();
        if preserve_existing {
            if let Ok(existing) = self.skill_agents(name) {
                for agent in existing {
                    if valid.contains(&agent)
                        && crate::domain::computer_use::skill_allowed(&agent, name, None)
                    {
                        selected.insert(agent);
                    }
                }
            }
        }
        match scope {
            SkillAssignmentScope::AllAgents => {
                for agent in all_agents {
                    if crate::domain::computer_use::skill_allowed(&agent, name, None) {
                        selected.insert(agent);
                    }
                }
            }
            SkillAssignmentScope::SpecificAgents => {
                for agent in target_agents {
                    if valid.contains(agent)
                        && crate::domain::computer_use::skill_allowed(agent, name, None)
                    {
                        selected.insert(agent.clone());
                    }
                }
            }
        }
        let agents: Vec<String> = selected.into_iter().collect();
        self.replace_skill_agents(name, &agents)
            .map_err(|e| AssistantMemoryError::Installation(e.to_string()))?;
        Ok(agents)
    }
    pub(super) fn initialize_assignments(&self) -> Result<(), SkillError> {
        if self.agents.get().is_none() {
            return Ok(());
        }
        let agents = self.internal_agent_codes()?;
        let mut repo = self.repository.lock().unwrap();
        repo.initialize_agents_skills(&agents)
    }
    fn validate_agent(&self, agent: &str) -> Result<(), SkillError> {
        if self.internal_agent_codes()?.iter().any(|a| a == agent) {
            Ok(())
        } else {
            Err(SkillError::InvalidAgent)
        }
    }
    pub fn agent_skills(&self, agent: &str) -> Result<Vec<RegistrySkillListItem>, SkillError> {
        self.validate_agent(agent)?;
        self.registry_items(RegistrySkillListQuery { search: None }, Some(agent))
    }

    /// Platform Agents and PersonAIs receive grants. Legacy workspace-local Agents keep
    /// running with an empty skill set; management APIs still reject unknown IDs.
    pub fn effective_agent_skills(
        &self,
        agent: &str,
    ) -> Result<Vec<RegistrySkillListItem>, SkillError> {
        match self.agent_skills(agent) {
            Ok(items) => Ok(items
                .into_iter()
                .filter(|s| s.assigned && s.available)
                .collect()),
            Err(SkillError::InvalidAgent) => Ok(vec![]),
            Err(error) => Err(error),
        }
    }
    /// Live authorization only: never read skill documents or cache grants per run.
    pub(crate) fn effective_agent_skill_names(
        &self,
        agent: &str,
    ) -> Result<BTreeSet<String>, SkillError> {
        let _guard = self.capabilities.get().map(|r| r.assignment_guard());
        let agents = self.internal_agent_codes()?;
        if !agents.iter().any(|code| code == agent) {
            return Ok(BTreeSet::new());
        }
        let mut repo = self.repository.lock().unwrap();
        repo.initialize_agents_skills(&agents)?;
        let assigned = repo
            .list_assignments()?
            .into_iter()
            .filter(|a| a.agent_code == agent && a.enabled)
            .map(|a| a.skill_name)
            .collect::<BTreeSet<_>>();
        Ok(repo
            .list_registry_skills()?
            .into_iter()
            .filter(|s| {
                assigned.contains(&s.skill_name)
                    && s.available
                    && self.skill_available(&s.skill_name)
                    && crate::domain::computer_use::skill_allowed(
                        agent,
                        &s.skill_name,
                        s.provider_pack_id.as_deref(),
                    )
            })
            .map(|s| s.skill_name)
            .collect())
    }
    pub fn replace_agent_skills(&self, agent: &str, names: &[String]) -> Result<(), SkillError> {
        let _guard = self.capabilities.get().map(|r| r.assignment_guard());
        self.validate_agent(agent)?;
        self.initialize_assignments()?;
        let mut repo = self.repository.lock().unwrap();
        let skills = repo.list_registry_skills()?;
        for name in names {
            if skills.iter().any(|skill| {
                skill.skill_name == *name
                    && !crate::domain::computer_use::skill_allowed(
                        agent,
                        name,
                        skill.provider_pack_id.as_deref(),
                    )
            }) {
                return Err(SkillError::Unavailable);
            }
            if !skills
                .iter()
                .any(|s| &s.skill_name == name && s.available && self.skill_available(name))
            {
                return Err(SkillError::Unavailable);
            }
        }
        repo.replace_agent_skills(agent, names)
    }
    pub fn skill_agents(&self, name: &str) -> Result<Vec<String>, SkillError> {
        self.initialize_assignments()?;
        let mut repo = self.repository.lock().unwrap();
        if !repo
            .list_registry_skills()?
            .iter()
            .any(|s| s.skill_name == name)
        {
            return Err(SkillError::NotFound);
        }
        Ok(repo
            .list_assignments()?
            .into_iter()
            .filter(|a| a.skill_name == name && a.enabled)
            .filter(|a| crate::domain::computer_use::skill_allowed(&a.agent_code, name, None))
            .map(|a| a.agent_code)
            .collect())
    }
    /// All agents with an assignment row for `name`, including explicitly
    /// disabled tombstones. Capability-pack reconcile reads this so automatic
    /// non-isolated grants never restore a skill the user deselected (P2-7).
    pub fn skill_assignment_agents(&self, name: &str) -> Result<BTreeSet<String>, SkillError> {
        self.initialize_assignments()?;
        let mut repo = self.repository.lock().unwrap();
        Ok(repo
            .list_assignments()?
            .into_iter()
            .filter(|assignment| assignment.skill_name == name)
            .map(|assignment| assignment.agent_code)
            .collect())
    }
    /// Per-pack open skill-grant work: names of currently available pack skills
    /// that no agent holds enabled. Packs whose skills are all assigned (or
    /// that own no skills) are omitted.
    pub fn unassigned_pack_skills(&self) -> Result<BTreeMap<String, Vec<String>>, SkillError> {
        let summary = self
            .repository
            .lock()
            .unwrap()
            .list_pack_skill_assignment_summary()?;
        let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for item in summary {
            if item.assigned_agent_count > 0 || !self.skill_available(&item.skill_name) {
                continue;
            }
            groups
                .entry(item.pack_id)
                .or_default()
                .push(item.skill_name);
        }
        Ok(groups)
    }
    pub fn replace_skill_agents(&self, name: &str, agents: &[String]) -> Result<(), SkillError> {
        let _guard = self.capabilities.get().map(|r| r.assignment_guard());
        let valid = self
            .internal_agent_codes()?
            .into_iter()
            .collect::<std::collections::BTreeSet<_>>();
        if agents.iter().any(|agent| !valid.contains(agent)) {
            return Err(SkillError::InvalidAgent);
        }
        self.initialize_assignments()?;
        let mut repo = self.repository.lock().unwrap();
        let skill = repo
            .list_registry_skills()?
            .into_iter()
            .find(|s| s.skill_name == name)
            .ok_or(SkillError::NotFound)?;
        if agents.iter().any(|agent| {
            !crate::domain::computer_use::skill_allowed(
                agent,
                name,
                skill.provider_pack_id.as_deref(),
            )
        }) {
            return Err(SkillError::Unavailable);
        }
        if (!skill.available || !self.skill_available(name)) && !agents.is_empty() {
            return Err(SkillError::Unavailable);
        }
        repo.replace_skill_agents(name, agents)
    }
    pub fn register_pack_skill(
        &self,
        pack: &str,
        name: &str,
        path: &Path,
        enabled: bool,
    ) -> Result<(), SkillError> {
        let mut repo = self.repository.lock().unwrap();
        if repo
            .list_registry_skills()?
            .iter()
            .any(|s| s.skill_name == name && s.provider_pack_id.as_deref() != Some(pack))
        {
            return Err(SkillError::DuplicateSkill);
        }
        let now = current_timestamp();
        repo.upsert_registry_skill(&RegistrySkill {
            skill_name: name.into(),
            provider_pack_id: Some(pack.into()),
            available: enabled,
            source_ref: pack.into(),
            source_type: SkillSourceType::BuiltIn,
            registry_path: path.display().to_string(),
            declared_version: None,
            update_status: SkillUpdateStatus::Manual,
            managed_by: SkillManagedBy::BuiltIn,
            last_checked_at: None,
            last_updated_at: None,
            last_error: None,
            created_at: now.clone(),
            updated_at: now,
        })
    }
    pub fn delete_pack_skills(&self, pack: &str) -> Result<Vec<String>, SkillError> {
        self.repository.lock().unwrap().delete_pack_skills(pack)
    }
}
