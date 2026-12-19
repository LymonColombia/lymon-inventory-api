//! `/v1/suppliers`. Tenant-wide: no location scope applies to the catalog.

use axum::{Router, extract::State, routing::get};

use crate::{
    app::AppState,
    catalog::{
        models::item_dto::ItemResponse,
        models::supplier_dto::{
            CreateSupplierRequest, DeleteSupplierQuery, ListSuppliersQuery, SupplierResponse,
            UpdateSupplierRequest,
        },
        repos::{
            item::{self as items, ItemFilter},
            supplier as repo,
        },
        routes::item::response as item_response,
        services::supplier as service,
    },
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::SupplierId,
        pagination::{Page, PageParams},
        response::{ApiResponse, NoContent},
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/suppliers", get(list).post(create))
        .route("/suppliers/{id}", get(show).patch(update).delete(remove))
        .route("/suppliers/{id}/items", get(supplier_items))
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(filter): Query<ListSuppliersQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<SupplierResponse>>, AppError> {
    principal.require(Permission::View)?;
    let page = page.resolve()?;
    let q = filter.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
    let (suppliers, total) = repo::list(&state.pool, principal.tenant_id, q, page).await?;
    Ok(ApiResponse::ok(
        Page::new(suppliers, page, total).map(SupplierResponse::from),
    ))
}

async fn show(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<SupplierId>,
) -> Result<ApiResponse<SupplierResponse>, AppError> {
    principal.require(Permission::View)?;
    let supplier = repo::find(&state.pool, principal.tenant_id, id)
        .await?
        .ok_or_else(service::not_found)?;
    Ok(ApiResponse::ok(supplier.into()))
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateSupplierRequest>,
) -> Result<ApiResponse<SupplierResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let supplier = service::create(&state.pool, &principal, body.into()).await?;
    Ok(ApiResponse::created(supplier.into()))
}

async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<SupplierId>,
    Json(body): Json<UpdateSupplierRequest>,
) -> Result<ApiResponse<SupplierResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let supplier = service::update(&state.pool, &principal, id, body).await?;
    Ok(ApiResponse::ok(supplier.into()))
}

async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<SupplierId>,
    Query(query): Query<DeleteSupplierQuery>,
) -> Result<NoContent, AppError> {
    principal.require(Permission::Manage)?;
    service::delete(&state.pool, &principal, id, query.unassign_items).await?;
    Ok(NoContent)
}

/// The supplier's items, like `GET /v1/items?supplierId=`, but 404 when the
/// supplier doesn't exist.
async fn supplier_items(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<SupplierId>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<ItemResponse>>, AppError> {
    principal.require(Permission::View)?;
    let page = page.resolve()?;
    repo::find(&state.pool, principal.tenant_id, id)
        .await?
        .ok_or_else(service::not_found)?;
    let filter = ItemFilter {
        supplier_id: Some(id),
        ..ItemFilter::default()
    };
    let (found, total) = items::list(&state.pool, principal.tenant_id, &filter, page).await?;
    Ok(ApiResponse::ok(
        Page::new(found, page, total).map(item_response),
    ))
}
