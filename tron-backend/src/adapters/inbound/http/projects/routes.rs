use super::handler::{
    archive_project, archive_project_sessions, delete_project, get_project, list_projects,
    reorder_projects, save_project,
};
use crate::app::AppState;
use axum::{Router, routing::post};
pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/projects/list", post(list_projects))
        .route("/api/v1/projects/get", post(get_project))
        .route("/api/v1/projects/save", post(save_project))
        .route("/api/v1/projects/reorder", post(reorder_projects))
        .route(
            "/api/v1/projects/archive-sessions",
            post(archive_project_sessions),
        )
        .route("/api/v1/projects/archive", post(archive_project))
        .route("/api/v1/projects/delete", post(delete_project))
}
