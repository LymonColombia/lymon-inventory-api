//! `/v1/stock-templates` and `/v1/stock-templates/{id}/apply`.

use axum::{
    Router,
    extract::State,
    routing::{get, post},
};

use crate::{
    app::AppState,
    locations::{
        models::stock_template_dto::{
            ApplyStockTemplateRequest, CreateStockTemplateRequest, StockTemplateResponse,
        },
        repos::stock_template as repo,
        services::stock_template as service,
    },
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::StockTemplateId,
        pagination::{Page, PageParams},
        response::ApiResponse,
    },
    stock::models::level_dto::StockLevelResponse,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/stock-templates", get(list).post(create))
        .route("/stock-templates/{id}/apply", post(apply))
}

/// `GET /v1/stock-templates`. Tenant-wide: no location scope applies.
async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<StockTemplateResponse>>, AppError> {
    principal.require(Permission::View)?;
    let page = page.resolve()?;
    let (templates, total) = repo::list(&state.pool, principal.tenant_id, page).await?;
    Ok(ApiResponse::ok(
        Page::new(templates, page, total).map(StockTemplateResponse::from),
    ))
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateStockTemplateRequest>,
) -> Result<ApiResponse<StockTemplateResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let template = service::create(&state.pool, &principal, body).await?;
    Ok(ApiResponse::created(template.into()))
}

async fn apply(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<StockTemplateId>,
    Json(body): Json<ApplyStockTemplateRequest>,
) -> Result<ApiResponse<Vec<StockLevelResponse>>, AppError> {
    principal.require(Permission::Manage)?;
    let views = service::apply(&state.pool, &principal, id, body).await?;
    Ok(ApiResponse::ok(
        views
            .into_iter()
            .map(|view| StockLevelResponse::new(view.level, view.item_name, view.location_name))
            .collect(),
    ))
}
