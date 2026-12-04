use super::*;

impl TaskService {
    pub(super) fn ensure_active_workspace(&self, workspace_code: &str) -> Result<(), TaskError> {
        let active = self
            .workspaces
            .workspace_is_active(workspace_code)
            .map_err(map_workspace_error)?;
        if !active {
            return Err(TaskError::InvalidWorkspace);
        }
        Ok(())
    }
    pub(super) fn ensure_valid_parent(
        &self,
        parent_task_code: &str,
        workspace_code: Option<&str>,
        owner_assistant_code: Option<&str>,
    ) -> Result<(), TaskError> {
        let parent = self.get_task_record(parent_task_code)?;
        if parent.workspace_code.as_deref() != workspace_code
            || parent.owner_assistant_code.as_deref() != owner_assistant_code
            || parent.archived_at.is_some()
        {
            return Err(TaskError::InvalidParent);
        }
        Ok(())
    }

    pub(super) fn validated_assignees(
        &self,
        _workspace_code: &str,
        user_codes: Vec<String>,
    ) -> Result<Vec<TaskUserAssignment>, TaskError> {
        let mut unique = BTreeSet::new();
        user_codes
            .into_iter()
            .filter_map(normalized_required)
            .filter(|user_code| unique.insert(user_code.clone()))
            .map(|user_code| {
                Ok(TaskUserAssignment {
                    user_code,
                    assigned_at: current_timestamp(),
                })
            })
            .collect()
    }
}
