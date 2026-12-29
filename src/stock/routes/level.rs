//! Stock levels: how much of each item is in each location. Scoped: only the
//! locations the caller reaches show.

use axum::{Router, extract::State, routing::get};

use crate::{
    app::AppState,
    catalog::{repos::item as items, services::item::not_found as item_not_found},
    locations::services::location::reach,
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Path, Query},
        ids::ItemId,
        pagination::{Page, PageParams},
        response::ApiResponse,
    },
    stock::{
        models::level_dto::StockLevelResponse,
        repos::level::{self as repo, LevelView},
    },
};

pub fn router() -> Router<AppState> {
    Router::new().route("/items/{id}/stock", get(item_stock))
}

fn response(view: LevelView) -> StockLevelResponse {
    StockLevelResponse::new(view.level, view.item_name, view.location_name)
}

/// `GET /v1/items/{id}/stock`: where the item is, location by location.
async fn item_stock(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<ItemId>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<StockLevelResponse>>, AppError> {
    let reach = reach(&state.pool, &principal, Permission::View).await?;
    let page = page.resolve()?;
    items::find_view(&state.pool, principal.tenant_id, id)
        .await?
        .ok_or_else(item_not_found)?;
    let (levels, total) =
        repo::list_for_item(&state.pool, principal.tenant_id, id, &reach, page).await?;
    Ok(ApiResponse::ok(
        Page::new(levels, page, total).map(response),
    ))
}
