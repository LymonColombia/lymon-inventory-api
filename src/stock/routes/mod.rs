use axum::Router;

use crate::app::AppState;

pub mod level;

/// Every stock endpoint, nested under `/v1` by the app router.
pub fn router() -> Router<AppState> {
    Router::new().merge(level::router())
}
