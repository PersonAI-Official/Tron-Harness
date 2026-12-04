use axum::{
    Router,
    routing::{get, post},
};

use crate::app::AppState;

use super::handler;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/session-imports/onboarding-status",
            get(handler::onboarding_status),
        )
        .route(
            "/api/v1/session-imports/onboarding-dismiss",
            post(handler::onboarding_dismiss),
        )
        .route(
            "/api/v1/session-imports/discover",
            post(handler::discover),
        )
        .route(
            "/api/v1/session-imports/jobs",
            post(handler::start_job),
        )
        .route(
            "/api/v1/session-imports/jobs/{job_id}",
            get(handler::get_job),
        )
        .route(
            "/api/v1/session-imports/jobs/{job_id}/cancel",
            post(handler::cancel_job),
        )
}
