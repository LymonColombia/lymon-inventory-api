use axum::Router;

use crate::app::AppState;

pub mod level;
pub mod movement;
pub mod operation;
pub mod restock;

/// Every stock endpoint, nested under `/v1` by the app router.
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(level::router())
        .merge(operation::router())
        .merge(movement::router())
        .merge(restock::router())
}
