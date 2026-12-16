//! `GET /health` (the process is up) and `GET /ready` (it can reach Postgres).
//! Neither needs a token.

use axum::{Router, extract::State, routing::get};
use serde::Serialize;

use crate::{
    app::AppState,
    shared::{error::AppError, response::ApiResponse},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub status: &'static str,
}

async fn health() -> ApiResponse<Status> {
    ApiResponse::ok(Status { status: "ok" })
}

async fn ready(State(state): State<AppState>) -> Result<ApiResponse<Status>, AppError> {
    sqlx::query("SELECT 1")
        .execute(&state.pool)
        .await
        .map_err(|error| {
            tracing::warn!(%error, "database not reachable");
            AppError::Unavailable("The database is not reachable".into())
        })?;
    Ok(ApiResponse::ok(Status { status: "ready" }))
}
