use axum::Router;

use crate::app::AppState;

pub mod category;
pub mod item;
pub mod supplier;

/// Every catalog endpoint, nested under `/v1` by the app router.
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(category::router())
        .merge(supplier::router())
        .merge(item::router())
}
