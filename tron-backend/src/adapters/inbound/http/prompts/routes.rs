use axum::{Router, routing::post};

use crate::app::AppState;

use super::handler::analyze_template;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/prompts/analyze-template", post(analyze_template))
}
