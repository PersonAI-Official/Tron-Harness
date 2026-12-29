//! HTTP endpoint listing selectable agent avatars from all registered providers.

use std::collections::BTreeMap;

use axum::{
    Json,
    extract::State,
    http::header,
    response::{IntoResponse, Response},
};
use serde::Serialize;

use crate::{
    app::AppState,
    application::agent::AgentAvatarDescriptor,
    response::ApiResponse,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentAvatarsVo {
    avatars: Vec<AgentAvatarVo>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentAvatarVo {
    id: String,
    source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider_name: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    label: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image_url: Option<String>,
    pixelated: bool,
}

impl From<AgentAvatarDescriptor> for AgentAvatarVo {
    fn from(descriptor: AgentAvatarDescriptor) -> Self {
        Self {
            id: descriptor.id,
            source: descriptor.source,
            provider_id: descriptor.provider_id,
            provider_name: descriptor.provider_name,
            label: descriptor.label,
            image_url: descriptor.image_url,
            pixelated: descriptor.pixelated,
        }
    }
}

pub(super) async fn list_avatars(State(state): State<AppState>) -> Response {
    let avatars = state
        .agent_management
        .list_avatars()
        .into_iter()
        .map(AgentAvatarVo::from)
        .collect();
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(ApiResponse::protocol_success(AgentAvatarsVo { avatars })),
    )
        .into_response()
}
