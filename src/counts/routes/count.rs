use axum::{
    Router,
    extract::State,
    routing::{get, post, put},
};

use crate::{
    app::AppState,
    counts::{
        models::count_dto::{
            CountResponse, ListCountsQuery, OpenCountRequest, PostCountResponse,
            RecordCountLinesRequest,
        },
        services::count as service,
    },
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::CountId,
        pagination::{Page, PageParams},
        response::ApiResponse,
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/counts", get(list).post(create))
        .route("/counts/{id}", get(show))
        .route("/counts/{id}/lines", put(record_lines))
        .route("/counts/{id}/post", post(post_count))
        .route("/counts/{id}/cancel", post(cancel_count))
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<OpenCountRequest>,
) -> Result<ApiResponse<CountResponse>, AppError> {
    principal.require(Permission::Move)?;
    let count = service::open(&state.pool, &principal, body.location_id).await?;
    Ok(ApiResponse::created(count))
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListCountsQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<CountResponse>>, AppError> {
    principal.require(Permission::View)?;
    let page = page.resolve()?;
    let (counts, total) = service::list(&state.pool, &principal, query, page).await?;
    Ok(ApiResponse::ok(Page::new(counts, page, total)))
}

async fn show(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<CountId>,
) -> Result<ApiResponse<CountResponse>, AppError> {
    principal.require(Permission::View)?;
    let count = service::show(&state.pool, &principal, id).await?;
    Ok(ApiResponse::ok(count))
}

async fn record_lines(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<CountId>,
    Json(body): Json<RecordCountLinesRequest>,
) -> Result<ApiResponse<CountResponse>, AppError> {
    principal.require(Permission::Move)?;
    let count = service::record_lines(&state.pool, &principal, id, body).await?;
    Ok(ApiResponse::ok(count))
}

async fn post_count(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<CountId>,
) -> Result<ApiResponse<PostCountResponse>, AppError> {
    principal.require(Permission::Move)?;
    let response = service::post(&state.pool, &principal, id).await?;
    Ok(ApiResponse::ok(response))
}

async fn cancel_count(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<CountId>,
) -> Result<ApiResponse<CountResponse>, AppError> {
    principal.require(Permission::Move)?;
    let count = service::cancel(&state.pool, &principal, id).await?;
    Ok(ApiResponse::ok(count))
}
