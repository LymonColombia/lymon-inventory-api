use axum::Router;

use crate::app::AppState;

pub mod location;

/// Every locations endpoint, nested under `/v1` by the app router.
pub fn router() -> Router<AppState> {
    Router::new().merge(location::router())
}
