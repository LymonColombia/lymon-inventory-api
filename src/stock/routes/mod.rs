use axum::Router;

use crate::app::AppState;

pub mod alert;
pub mod level;
pub mod movement;
pub mod operation;
pub mod restock;

/// Every stock endpoint, nested under `/v1` by the app router.
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(alert::router())
        .merge(level::router())
        .merge(operation::router())
        .merge(movement::router())
        .merge(restock::router())
}
