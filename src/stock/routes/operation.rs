//! `/v1/operations`. Scoped: an operation is visible when one of its
//! movements touches a location in the caller's reach.

use axum::{Router, extract::State, http::HeaderMap, routing::get};

use crate::{
    app::AppState,
    locations::services::location::reach,
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::OperationId,
        pagination::{Page, PageParams},
        response::ApiResponse,
        scope::Reach,
    },
    stock::{
        models::operation::Operation,
        models::operation_dto::{
            BalanceResponse, ListOperationsQuery, OperationResponse, PostOperationRequest,
        },
        repos::operation as repo,
        services::operation as service,
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/operations", get(list).post(create))
        .route("/operations/{id}", get(show))
}

/// The `Idempotency-Key` header, trimmed; empty means absent.
pub fn idempotency_key(headers: &HeaderMap) -> Option<String> {
    headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_string)
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    headers: HeaderMap,
    Json(body): Json<PostOperationRequest>,
) -> Result<ApiResponse<OperationResponse>, AppError> {
    let posted = service::create(&state.pool, &principal, body, idempotency_key(&headers)).await?;
    let balances = posted
        .balances
        .into_iter()
        .map(|balance| BalanceResponse {
            item_id: balance.item_id,
            location_id: balance.location_id,
            quantity: balance.quantity,
        })
        .collect();
    let response = OperationResponse::from(posted.operation).with_balances(balances);
    Ok(if posted.created {
        ApiResponse::created(response)
    } else {
        ApiResponse::ok(response)
    })
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(filter): Query<ListOperationsQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<OperationResponse>>, AppError> {
    let reach = reach(&state.pool, &principal, Permission::View).await?;
    let page = page.resolve()?;
    let operation_filter = repo::OperationFilter {
        kind: filter.kind,
        reference_type: filter.reference_type,
        reference_id: filter.reference_id,
        from: filter.from,
        to: filter.to,
    };
    let (operations, total) = repo::list(
        &state.pool,
        principal.tenant_id,
        &reach,
        &operation_filter,
        page,
    )
    .await?;
    let operations = repo::with_lines(&state.pool, operations).await?;
    Ok(ApiResponse::ok(
        Page::new(operations, page, total).map(OperationResponse::from),
    ))
}

async fn show(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<OperationId>,
) -> Result<ApiResponse<OperationResponse>, AppError> {
    let reach = reach(&state.pool, &principal, Permission::View).await?;
    let operation = repo::find_by_id(&state.pool, principal.tenant_id, id)
        .await?
        .ok_or_else(|| AppError::not_found("OPERATION_NOT_FOUND", "Operation not found"))?;
    let operation = repo::with_lines(&state.pool, vec![operation])
        .await?
        .into_iter()
        .next()
        .expect("with_lines keeps the operation");
    if !visible(&operation, &reach) {
        return Err(AppError::not_found(
            "OPERATION_NOT_FOUND",
            "Operation not found",
        ));
    }
    Ok(ApiResponse::ok(operation.into()))
}

/// An operation is visible when one of its movements touches a location in
/// the caller's reach.
fn visible(operation: &Operation, reach: &Reach) -> bool {
    operation.lines.iter().any(|line| {
        line.from_location_id.is_some_and(|id| reach.contains(id))
            || line.to_location_id.is_some_and(|id| reach.contains(id))
    })
}
