//! `/v1/movements`.

use axum::{Router, extract::State, routing::get};

use crate::{
    app::AppState,
    locations::services::location::reach,
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::Query,
        pagination::{Page, PageParams},
        response::ApiResponse,
    },
    stock::{
        models::movement_dto::{ListMovementsQuery, MovementResponse},
        repos::movement as repo,
    },
};

pub fn router() -> Router<AppState> {
    Router::new().route("/movements", get(list))
}

async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(filter): Query<ListMovementsQuery>,
    Query(page): Query<PageParams>,
) -> Result<ApiResponse<Page<MovementResponse>>, AppError> {
    let reach = reach(&state.pool, &principal, Permission::View).await?;
    let page = page.resolve()?;
    let filter = repo::MovementFilter {
        item_id: filter.item_id,
        location_id: filter.location_id,
        kind: filter.kind,
        from: filter.from,
        to: filter.to,
    };
    let (views, total) =
        repo::list(&state.pool, principal.tenant_id, &reach, &filter, page).await?;
    Ok(ApiResponse::ok(Page::new(views, page, total).map(|view| {
        MovementResponse::new(
            view.movement,
            view.operation_id,
            view.operation_type,
            view.created_at,
        )
    })))
}
