//! `/v1/locations/{id}/restock-preview` and `/v1/locations/{id}/restock`.

use axum::{
    Router,
    extract::State,
    http::HeaderMap,
    routing::{get, post},
};

use crate::{
    app::AppState,
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path},
        ids::LocationId,
        response::ApiResponse,
    },
    stock::routes::operation::idempotency_key,
    stock::{
        models::operation_dto::{BalanceResponse, OperationResponse},
        models::restock_dto::{RestockPreviewResponse, RestockRequest, RestockResponse},
        services::restock as service,
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/locations/{id}/restock-preview", get(restock_preview))
        .route("/locations/{id}/restock", post(restock))
}

/// `GET /v1/locations/{id}/restock-preview`: nothing is written.
async fn restock_preview(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<LocationId>,
) -> Result<ApiResponse<RestockPreviewResponse>, AppError> {
    let preview = service::preview(&state.pool, &principal, id).await?;
    Ok(ApiResponse::ok(preview))
}

async fn restock(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<LocationId>,
    headers: HeaderMap,
    Json(body): Json<RestockRequest>,
) -> Result<ApiResponse<RestockResponse>, AppError> {
    principal.require(Permission::Move)?;
    let posted =
        service::create(&state.pool, &principal, id, body, idempotency_key(&headers)).await?;
    let operation = posted.operation.map(|operation| {
        let balances = posted
            .balances
            .into_iter()
            .map(|balance| BalanceResponse {
                item_id: balance.item_id,
                location_id: balance.location_id,
                quantity: balance.quantity,
            })
            .collect();
        OperationResponse::from(operation).with_balances(balances)
    });
    let response = RestockResponse {
        operation,
        lines: posted.lines,
    };
    Ok(if posted.created {
        ApiResponse::created(response)
    } else {
        ApiResponse::ok(response)
    })
}
