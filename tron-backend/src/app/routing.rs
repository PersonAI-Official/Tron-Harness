use axum::{Router, middleware};

use crate::adapters::inbound::http::{
    admin::{
        model_providers::{
            profile_routes as profile_model_provider_routes,
            public_routes as public_model_provider_routes,
        },
        navigation::routes as admin_navigation_routes,
        prompts::routes::routes as admin_prompt_routes,
        variables::routes::routes as admin_variable_routes,
        workspaces::routes as workspace_routes,
    },
    agents::routes::routes as agent_routes,
    auth::require_profile,
    automations::routes as automation_routes,
    capabilities::routes as capability_routes,
    chats::routes::routes as chat_routes,
    external_accounts::routes as external_account_routes,
    mcp::routes::management_routes as mcp_management_routes,
    models::routes::routes as model_routes,
    navigation::routes as navigation_routes,
    profiles::routes as profile_routes,
    projects::routes::routes as project_routes,
    prompts::routes::routes as prompt_routes,
    resources::routes::routes as resource_routes,
    session_imports::routes as session_import_routes,
    skills::routes::routes as skill_routes,
    system_config::routes as system_config_routes,
    tasks::routes as task_routes,
    terminals::routes::routes as terminal_routes,
    variables::routes::routes as variable_routes,
};

use super::AppState;

pub(super) fn build_protected_routes(state: &AppState) -> Router<AppState> {
    profile_model_provider_routes()
        .merge(admin_navigation_routes())
        .merge(admin_prompt_routes())
        .merge(admin_variable_routes())
        .merge(model_routes())
        .merge(prompt_routes())
        .merge(project_routes())
        .merge(crate::adapters::inbound::http::directories::routes())
        .merge(crate::adapters::inbound::http::connectors::routes())
        .merge(crate::adapters::inbound::http::topics::routes())
        .merge(workspace_routes())
        .merge(automation_routes())
        .merge(capability_routes())
        .merge(chat_routes())
        .merge(external_account_routes())
        .merge(crate::adapters::inbound::http::observability::routes())
        .merge(agent_routes())
        .merge(crate::adapters::inbound::http::assistants::routes())
        .merge(crate::adapters::inbound::http::skill_candidates::routes())
        .merge(mcp_management_routes())
        .merge(task_routes())
        .merge(variable_routes())
        .merge(resource_routes(&state.resources))
        .merge(session_import_routes())
        .merge(skill_routes())
        .merge(system_config_routes())
        .merge(crate::adapters::inbound::http::skins::routes())
        .merge(crate::adapters::inbound::http::person_ai::routes())
        .merge(navigation_routes())
        .merge(terminal_routes())
        // Layer order runs bottom-to-top: `require_profile` (request locale) →
        // `require_workspace` → handler. The capability permission guard is NOT
        // mounted here: it is a global layer on the assembled router
        // (`app::build_router_inner`) so it also covers the routes mounted
        // outside `build_protected_routes` (remote access, profiles, MCP
        // transport). It still runs before workspace scoping, so an
        // unauthorized pack request is rejected as CAPABILITY_PERMISSION_REQUIRED
        // without probing workspace/session ownership.
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            crate::adapters::inbound::http::chats::workspace_scope::require_workspace,
        ))
        .route_layer(middleware::from_fn_with_state(
            state.profiles.clone(),
            require_profile,
        ))
}

pub(super) fn build_profile_routes() -> Router<AppState> {
    profile_routes().merge(public_model_provider_routes())
}
