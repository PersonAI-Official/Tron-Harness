use super::*;

impl ShortTermMemoryService {
    pub(super) async fn goal_execution_state(
        &self,
        goal: &fw::GoalRecord,
    ) -> Result<GoalExecutionState, ShortTermMemoryError> {
        let framework = self.framework().await?;
        let runs = framework
            .runs()
            .map_err(|_| ShortTermMemoryError::StorageFailure)?
            .list(&goal.session_id)
            .await
            .map_err(error)?;
        let ids = runs
            .iter()
            .filter(|run| run.goal_id.as_deref() == Some(&goal.id))
            .map(|run| run.id)
            .collect::<std::collections::BTreeSet<_>>();
        let services = framework
            .services()
            .map_err(|_| ShortTermMemoryError::StorageFailure)?;
        let interactions = services
            .get::<fw::InteractionStoreService>()
            .ok_or(ShortTermMemoryError::StorageFailure)?;
        let pending = interactions
            .0
            .pending(&goal.session_id)
            .await
            .map_err(error)?;
        if pending.iter().any(|item| {
            ids.contains(&item.run_id) && matches!(item.request.kind, fw::InteractionKind::Input)
        }) {
            return Ok(GoalExecutionState::WaitingInput);
        }
        if pending.iter().any(|item| ids.contains(&item.run_id)) {
            return Ok(GoalExecutionState::WaitingApproval);
        }
        Ok(
            if runs
                .iter()
                .any(|run| ids.contains(&run.id) && run.status == fw::ManagedRunStatus::Running)
            {
                GoalExecutionState::Running
            } else {
                GoalExecutionState::Idle
            },
        )
    }

    pub fn resume_goal_at_revision(
        &self,
        command: GoalSessionCommand,
        expected: u64,
    ) -> Result<ShortTermMemoryGoalView, ShortTermMemoryError> {
        blocking(async {
            let framework = self.framework().await?;
            let goals = framework
                .goals()
                .map_err(|_| ShortTermMemoryError::StorageFailure)?;
            let sessions = framework
                .sessions()
                .map_err(|_| ShortTermMemoryError::StorageFailure)?;
            let db = self.host.shared_database().await.map_err(error)?;
            let goal = db
                .transaction(async {
                    let mut goal = self
                        .resolve_goal(&command)
                        .await
                        .map_err(|_| fw::StateError::Conflict)?;
                    if goal.revision != expected
                        || sessions.get(&command.session_code).await?.status
                            != fw::SessionStatus::Active
                    {
                        return Err(fw::StateError::Conflict);
                    }
                    if goal.max_runs != 0 {
                        let revision = goal.revision;
                        goal.max_runs = 0;
                        goal = goals.update(goal, revision).await?;
                    }
                    let goal = goals
                        .transition(&goal.id, goal.revision, fw::GoalStatus::Active, None)
                        .await?;
                    crate::adapters::outbound::persistence::sqlite::SqliteChatRepository::enable_goal_auto_approve(
                        &self.host, &command.session_code,
                    ).await?;
                    Ok(goal)
                })
                .await
                .map_err(error)?;
            self.view(goal).await
        })
    }

    pub fn fail_goal_resume(
        &self,
        session: &str,
        id: &str,
        expected: u64,
    ) -> Result<(), ShortTermMemoryError> {
        blocking(async {
            let framework = self.framework().await?;
            let goals = framework
                .goals()
                .map_err(|_| ShortTermMemoryError::StorageFailure)?;
            let goal = goals.get(id).await.map_err(error)?;
            // The framework may already have recorded the failure. A later
            // pause, edit or cancellation also wins over this old attempt.
            if goal.session_id == session
                && goal.status == fw::GoalStatus::Active
                && goal.revision == expected
            {
                match goals
                    .transition(
                        id,
                        expected,
                        fw::GoalStatus::Paused,
                        Some("execution_failed".into()),
                    )
                    .await
                {
                    Ok(_) | Err(fw::StateError::Conflict) => {}
                    Err(e) => return Err(error(e)),
                }
            }
            Ok(())
        })
    }
}
