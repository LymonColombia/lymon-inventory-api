//! `GET /health` (the process is up) and `GET /ready` (it can reach Postgres).
//! Neither needs a token.

use std::time::Duration;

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

/// The whole check, connection and query, must finish within this.
const READY_TIMEOUT: Duration = Duration::from_secs(2);

async fn ready(State(state): State<AppState>) -> Result<ApiResponse<Status>, AppError> {
    let check = sqlx::query("SELECT 1").execute(&state.pool);
    match tokio::time::timeout(READY_TIMEOUT, check).await {
        Ok(Ok(_)) => Ok(ApiResponse::ok(Status { status: "ready" })),
        Ok(Err(error)) => {
            tracing::warn!(%error, "database not reachable");
            Err(AppError::Unavailable(
                "The database is not reachable".into(),
            ))
        }
        Err(_) => {
            tracing::warn!("database check timed out");
            Err(AppError::Unavailable(
                "The database is not reachable".into(),
            ))
        }
    }
}
