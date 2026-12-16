//! `/v1/categories`. Tenant-wide: no location scope applies to the catalog.

use axum::{
    Router,
    extract::State,
    routing::{get, patch},
};

use crate::{
    app::AppState,
    catalog::{
        models::category_dto::{
            CategoryResponse, CreateCategoryRequest, ListCategoriesQuery, UpdateCategoryRequest,
        },
        repos::category as repo,
        services::category as service,
    },
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::CategoryId,
        pagination::{Page, PageParams},
        response::{ApiResponse, NoContent},
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/categories", get(list).post(create))
        .route("/categories/{id}", patch(update).delete(remove))
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(filter): Query<ListCategoriesQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<CategoryResponse>>, AppError> {
    principal.require(Permission::View)?;
    let page = page.resolve()?;
    let q = filter.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
    let (categories, total) = repo::list(&state.pool, principal.tenant_id, q, page).await?;
    Ok(ApiResponse::ok(
        Page::new(categories, page, total).map(CategoryResponse::from),
    ))
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateCategoryRequest>,
) -> Result<ApiResponse<CategoryResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let category = service::create(&state.pool, &principal, body.into()).await?;
    Ok(ApiResponse::created(category.into()))
}

async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<CategoryId>,
    Json(body): Json<UpdateCategoryRequest>,
) -> Result<ApiResponse<CategoryResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let category = service::update(&state.pool, &principal, id, body).await?;
    Ok(ApiResponse::ok(category.into()))
}

async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<CategoryId>,
) -> Result<NoContent, AppError> {
    principal.require(Permission::Manage)?;
    service::delete(&state.pool, &principal, id).await?;
    Ok(NoContent)
}
