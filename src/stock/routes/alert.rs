//! `/v1/alerts/low-stock`. Scoped: only levels in the caller's reach.

use axum::{Router, extract::State, routing::get};

use crate::{
    app::AppState,
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::Query,
        pagination::{Page, PageParams},
        response::ApiResponse,
    },
    stock::{
        models::level_dto::{LowStockQuery, StockLevelResponse},
        repos::level::LevelView,
        services::low_stock as service,
    },
};

pub fn router() -> Router<AppState> {
    Router::new().route("/alerts/low-stock", get(list))
}

fn response(view: LevelView) -> StockLevelResponse {
    StockLevelResponse::new(view.level, view.item_name, view.location_name)
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<LowStockQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<StockLevelResponse>>, AppError> {
    principal.require(Permission::View)?;
    let page = page.resolve()?;
    let (views, total) = service::list(&state.pool, &principal, query.location_id, page).await?;
    Ok(ApiResponse::ok(Page::new(views, page, total).map(response)))
}
