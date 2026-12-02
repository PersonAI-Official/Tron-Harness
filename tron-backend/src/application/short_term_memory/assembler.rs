use crate::domain::{
    agent::AgentMessage,
    short_term_memory::{ShortTermMemoryGoalView, ShortTermMemoryTodo, TodoStatus},
};
pub(crate) fn active_pending_todos(todos: &[ShortTermMemoryTodo]) -> Vec<&ShortTermMemoryTodo> {
    todos
        .iter()
        .filter(|todo| matches!(todo.status, TodoStatus::Pending | TodoStatus::InProgress))
        .collect()
}

pub(crate) fn render_active_goal(goal_view: Option<&ShortTermMemoryGoalView>) -> Option<String> {
    let goal_view = goal_view?;
    let mut text = format!(
        "<active-goal code=\"{}\">\nStatus: {}\nObjective: {}\n",
        goal_view.goal.goal_code,
        goal_view.goal.status,
        goal_view.goal.objective_markdown.trim()
    );
    if let Some(verdict) = &goal_view.goal.last_verdict {
        text.push_str(&format!("Last judge verdict: {verdict}\n"));
    }
    if let Some(reason) = &goal_view.goal.last_reason {
        text.push_str(&format!("Last judge reason: {reason}\n"));
    }
    if let Some(blocked_reason) = &goal_view.goal.blocked_reason {
        text.push_str(&format!("Blocked reason: {blocked_reason}\n"));
    }
    text.push_str("</active-goal>");
    Some(text)
}

pub(crate) fn render_active_todos(
    todos: &[&ShortTermMemoryTodo],
    omitted_count: usize,
) -> Option<String> {
    if todos.is_empty() && omitted_count == 0 {
        return None;
    }
    let mut text = String::from("<active-todos>\n");
    for todo in todos {
        text.push_str(&format!(
            "- [{}] {} ({})\n",
            todo.status.code(),
            todo.content,
            todo.priority.code()
        ));
    }
    if omitted_count > 0 {
        text.push_str(&format!(
            "... (+{omitted_count} more pending/in-progress todos omitted to fit context budget)\n"
        ));
    }
    text.push_str("</active-todos>");
    Some(text)
}

pub(crate) fn estimate_messages_tokens(messages: &[AgentMessage]) -> u32 {
    messages.iter().fold(0u32, |total, message| {
        let tokens = crate::domain::agent::estimate_agent_message_tokens(
            message,
            crate::domain::agent::ImageTokenModelFamily::Generic,
        )
        .min(u32::MAX as usize) as u32;
        total.saturating_add(tokens)
    })
}
