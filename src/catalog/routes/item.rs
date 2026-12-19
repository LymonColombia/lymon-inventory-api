//! `/v1/items`. Tenant-wide: no location scope applies to the catalog.
//! `GET /v1/items/{id}/stock` comes with locations, since it is scoped.

use axum::{Router, extract::State, routing::get};

use crate::{
    app::AppState,
    catalog::{
        models::item_dto::{CreateItemRequest, ItemResponse, ListItemsQuery, UpdateItemRequest},
        repos::item::{self as repo, ItemFilter, ItemView},
        services::item as service,
    },
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::{ItemId, TenantId},
        pagination::{Page, PageParams},
        response::{ApiResponse, NoContent},
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/items", get(list).post(create))
        .route("/items/{id}", get(show).patch(update).delete(remove))
}

pub fn response(view: ItemView) -> ItemResponse {
    ItemResponse::new(
        view.item,
        view.category_name,
        view.supplier_name,
        view.total_stock,
    )
}

/// The item as the API shows it, read after a write.
async fn reload(state: &AppState, tenant: TenantId, id: ItemId) -> Result<ItemResponse, AppError> {
    repo::find_view(&state.pool, tenant, id)
        .await?
        .map(response)
        .ok_or_else(service::not_found)
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListItemsQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<ItemResponse>>, AppError> {
    principal.require(Permission::View)?;
    let page = page.resolve()?;
    let filter = ItemFilter {
        q: query.q.as_deref().map(str::trim).filter(|q| !q.is_empty()),
        category_id: query.category_id,
        supplier_id: query.supplier_id,
        kind: query.kind,
        sellable: query.sellable,
        active: query.active,
        low_stock: query.low_stock,
    };
    let (items, total) = repo::list(&state.pool, principal.tenant_id, &filter, page).await?;
    Ok(ApiResponse::ok(Page::new(items, page, total).map(response)))
}

async fn show(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<ItemId>,
) -> Result<ApiResponse<ItemResponse>, AppError> {
    principal.require(Permission::View)?;
    Ok(ApiResponse::ok(
        reload(&state, principal.tenant_id, id).await?,
    ))
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateItemRequest>,
) -> Result<ApiResponse<ItemResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let item = service::create(&state.pool, &principal, body.into()).await?;
    Ok(ApiResponse::created(
        reload(&state, principal.tenant_id, item.id).await?,
    ))
}

async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<ItemId>,
    Json(body): Json<UpdateItemRequest>,
) -> Result<ApiResponse<ItemResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let item = service::update(&state.pool, &principal, id, body).await?;
    Ok(ApiResponse::ok(
        reload(&state, principal.tenant_id, item.id).await?,
    ))
}

async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<ItemId>,
) -> Result<NoContent, AppError> {
    principal.require(Permission::Manage)?;
    service::delete(&state.pool, &principal, id).await?;
    Ok(NoContent)
}
