//! Stock levels: how much of each item is in each location. Scoped: only the
//! locations the caller reaches show.

use axum::{
    Router,
    extract::State,
    routing::{get, put},
};

use crate::{
    app::AppState,
    catalog::{repos::item as items, services::item::not_found as item_not_found},
    locations::services::location::reach,
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::{ItemId, LocationId},
        pagination::{Page, PageParams},
        response::ApiResponse,
    },
    stock::{
        models::level_dto::{LocationStockQuery, SetTargetsRequest, StockLevelResponse},
        repos::level::{self as repo, LevelView},
        services::level as service,
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/items/{id}/stock", get(item_stock))
        .route("/locations/{id}/stock", get(location_stock))
        .route("/locations/{id}/targets", put(set_targets))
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

/// `GET /v1/locations/{id}/stock`: the stock of the location, with or
/// without the stock of its subtree.
async fn location_stock(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<LocationId>,
    Query(query): Query<LocationStockQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<StockLevelResponse>>, AppError> {
    principal.require(Permission::View)?;
    let include_descendants = query.include_descendants.unwrap_or(false);
    let page = page.resolve()?;
    let (views, total) =
        service::location_stock(&state.pool, &principal, id, include_descendants, page).await?;
    Ok(ApiResponse::ok(Page::new(views, page, total).map(response)))
}

async fn set_targets(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<LocationId>,
    Json(body): Json<SetTargetsRequest>,
) -> Result<ApiResponse<Vec<StockLevelResponse>>, AppError> {
    principal.require(Permission::Manage)?;
    let levels = service::set_targets(&state.pool, &principal, id, body).await?;
    Ok(ApiResponse::ok(levels.into_iter().map(response).collect()))
}
