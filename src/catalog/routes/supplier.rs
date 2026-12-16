//! `/v1/suppliers`. Tenant-wide: no location scope applies to the catalog.
//! `GET /v1/suppliers/{id}/items` comes with the items endpoints.

use axum::{Router, extract::State, routing::get};

use crate::{
    app::AppState,
    catalog::{
        models::supplier_dto::{
            CreateSupplierRequest, DeleteSupplierQuery, ListSuppliersQuery, SupplierResponse,
            UpdateSupplierRequest,
        },
        repos::supplier as repo,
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
