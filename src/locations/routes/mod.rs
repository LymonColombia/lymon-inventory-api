use axum::Router;

use crate::app::AppState;

pub mod location;
pub mod stock_template;

/// Every locations endpoint, nested under `/v1` by the app router.
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(location::router())
        .merge(stock_template::router())
}
