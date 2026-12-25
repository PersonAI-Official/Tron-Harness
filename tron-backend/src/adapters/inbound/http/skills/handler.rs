use super::response::*;
use crate::adapters::inbound::http::auth::RequestAuthContext;
use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};

use std::collections::HashMap;

use crate::{
    application::{
        agent::{FrameworkHost, query_installed_capability_packs},
        skill::SkillRegistryService,
    },
    domain::skill::{RegistrySkillListQuery, SkillSearchMode},
    response::ApiResponse,
};

async fn load_pack_names(
    framework: &FrameworkHost,
    locale: &str,
    has_pack_skills: bool,
) -> HashMap<String, String> {
    if !has_pack_skills {
        return HashMap::new();
    }
    let root = framework.pack_root().to_path_buf();
    let locale = locale.to_owned();
    match tokio::task::spawn_blocking(move || {
        query_installed_capability_packs(&root, &locale, false, None)
    })
    .await
    {
        Ok(Ok(packs)) => packs
            .into_iter()
            .filter_map(|pack| {
                let name = pack.name.trim();
                (!name.is_empty()).then(|| (pack.id, name.to_owned()))
            })
            .collect(),
        Ok(Err(error)) => {
            tracing::warn!(%error, "failed to load capability pack names for skills response");
            HashMap::new()
        }
        Err(error) => {
            tracing::warn!(%error, "capability pack name lookup task panicked");
            HashMap::new()
        }
    }
}

use super::{
    error_mapper::skill_error_response,
    request::{
        AgentSkillsRequest, InstallRegistrySkillRequest, RegistrySkillsQuery, SearchSkillsRequest,
        SkillAgentsRequest,
    },
};

pub async fn search_skills(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    Json(request): Json<SearchSkillsRequest>,
) -> Response {
    match skills.search_marketplace(
        &request.query,
        request.mode.unwrap_or(SkillSearchMode::Find),
    ) {
        Ok(records) => Json(ApiResponse::protocol_success(
            records
                .into_iter()
                .map(SkillSearchCandidateVo::from)
                .collect::<Vec<_>>(),
        ))
        .into_response(),
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

pub async fn list_registry_skills(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    State(framework): State<FrameworkHost>,
    Query(query): Query<RegistrySkillsQuery>,
) -> Response {
    match skills.list_registry(RegistrySkillListQuery {
        search: query.search,
    }) {
        Ok(records) => {
            let has_pack_skills = records.iter().any(|s| s.provider_pack_id.is_some());
            let pack_names = load_pack_names(&framework, &auth.locale, has_pack_skills).await;
            Json(ApiResponse::protocol_success(skill_list(
                records,
                &auth.locale,
                &pack_names,
            )))
            .into_response()
        }
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

pub async fn get_registry_skill(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    State(framework): State<FrameworkHost>,
    Path(skill_name): Path<String>,
) -> Response {
    match skills.get_registry_skill(&skill_name) {
        Ok(record) => {
            let pack_names =
                load_pack_names(&framework, &auth.locale, record.provider_pack_id.is_some()).await;
            let vo = skill_detail(record, &auth.locale, &pack_names);
            Json(ApiResponse::protocol_success(vo)).into_response()
        }
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

pub async fn install_registry_skill(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    Json(request): Json<InstallRegistrySkillRequest>,
) -> Response {
    match skills.install_skill(request.into()) {
        Ok(record) => (
            StatusCode::CREATED,
            Json(ApiResponse::protocol_success(
                SkillRegistryMutationResultVo::from(record),
            )),
        )
            .into_response(),
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

pub async fn uninstall_registry_skill(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    Path(skill_name): Path<String>,
) -> Response {
    match skills.uninstall_skill(&skill_name) {
        Ok(record) => Json(ApiResponse::protocol_success(
            SkillRegistryUninstallResultVo::from(record),
        ))
        .into_response(),
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

pub async fn rescan_registry_skills(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
) -> Response {
    match skills.rescan_registry() {
        Ok(record) => Json(ApiResponse::protocol_success(
            SkillRegistrySyncResultVo::from(record),
        ))
        .into_response(),
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

pub async fn check_registry_skill_updates(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
) -> Response {
    match skills.check_updates() {
        Ok(record) => Json(ApiResponse::protocol_success(
            SkillRegistrySyncResultVo::from(record),
        ))
        .into_response(),
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

pub async fn update_registry_skills(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
) -> Response {
    match skills.update_registry() {
        Ok(record) => Json(ApiResponse::protocol_success(
            SkillRegistrySyncResultVo::from(record),
        ))
        .into_response(),
        Err(error) => skill_error_response(error, &auth.locale),
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SkillAgentsVo {
    agent_codes: Vec<String>,
}

pub async fn get_skill_agents(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    Path(name): Path<String>,
) -> Response {
    match skills.skill_agents(&name) {
        Ok(agent_codes) => {
            Json(ApiResponse::protocol_success(SkillAgentsVo { agent_codes })).into_response()
        }
        Err(e) => skill_error_response(e, &auth.locale),
    }
}
pub async fn put_skill_agents(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    Path(name): Path<String>,
    Json(body): Json<SkillAgentsRequest>,
) -> Response {
    match skills.replace_skill_agents(&name, &body.agent_codes) {
        Ok(()) => get_skill_agents(auth, State(skills), Path(name)).await,
        Err(e) => skill_error_response(e, &auth.locale),
    }
}
pub async fn get_agent_skills(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    State(framework): State<FrameworkHost>,
    Path(agent): Path<String>,
) -> Response {
    match skills.agent_skills(&agent) {
        Ok(items) => {
            let has_pack_skills = items.iter().any(|s| s.provider_pack_id.is_some());
            let pack_names = load_pack_names(&framework, &auth.locale, has_pack_skills).await;
            Json(ApiResponse::protocol_success(skill_list(
                items,
                &auth.locale,
                &pack_names,
            )))
            .into_response()
        }
        Err(e) => skill_error_response(e, &auth.locale),
    }
}
pub async fn put_agent_skills(
    auth: RequestAuthContext,
    State(skills): State<SkillRegistryService>,
    State(framework): State<FrameworkHost>,
    Path(agent): Path<String>,
    Json(body): Json<AgentSkillsRequest>,
) -> Response {
    match skills.replace_agent_skills(&agent, &body.skill_names) {
        Ok(()) => get_agent_skills(auth, State(skills), State(framework), Path(agent)).await,
        Err(e) => skill_error_response(e, &auth.locale),
    }
}
