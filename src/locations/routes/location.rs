//! `/v1/locations`. Scoped: a location outside the caller's reach answers 404.

use std::collections::{HashMap, HashSet};

use axum::{
    Router,
    extract::State,
    response::{IntoResponse, Response},
    routing::{get, put},
};

use crate::{
    app::AppState,
    locations::{
        models::{
            location::{ExternalRef, Location},
            location_dto::{
                CreateLocationRequest, ListLocationsQuery, LocationResponse, LocationTreeNode,
                UpdateLocationRequest, UpsertLocationByRefRequest,
            },
        },
        repos::location::{self as repo, LocationFilter},
        services::location as service,
    },
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        extract::{Json, Path, Query},
        ids::{LocationId, TenantId},
        pagination::{Page, PageParams},
        response::{ApiResponse, NoContent},
        scope::{Reach, location_not_found},
    },
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/locations", get(list).post(create))
        .route("/locations/{id}", get(show).patch(update).delete(remove))
        .route(
            "/locations/by-ref/{source}/{type}/{external_id}",
            put(upsert_by_ref),
        )
}

/// `?tree=true` answers the nested tree, unpaged; otherwise a flat page.
async fn list(
    State(state): State<AppState>,
    principal: Principal,
    Query(query): Query<ListLocationsQuery>,
    Query(page): Query<PageParams>,
) -> Result<Response, AppError> {
    let reach = service::reach(&state.pool, &principal, Permission::View).await?;
    if query.tree == Some(true) {
        let all = repo::all(&state.pool, principal.tenant_id, &reach).await?;
        return Ok(ApiResponse::ok(tree(all)).into_response());
    }
    let page = page.resolve()?;
    let filter = LocationFilter {
        parent_id: query.parent_id,
        kind: query.kind,
        q: query.q.as_deref().map(str::trim).filter(|q| !q.is_empty()),
    };
    let (locations, total) =
        repo::list(&state.pool, principal.tenant_id, &reach, &filter, page).await?;
    Ok(
        ApiResponse::ok(Page::new(locations, page, total).map(LocationResponse::from))
            .into_response(),
    )
}

/// Nests the locations under their parents. A location whose parent the
/// caller can't see starts a tree of its own.
fn tree(locations: Vec<Location>) -> Vec<LocationTreeNode> {
    let visible: HashSet<LocationId> = locations.iter().map(|l| l.id).collect();
    let mut children: HashMap<Option<LocationId>, Vec<Location>> = HashMap::new();
    for location in locations {
        let parent = location.parent_id.filter(|id| visible.contains(id));
        children.entry(parent).or_default().push(location);
    }
    fn build(
        parent: Option<LocationId>,
        children: &mut HashMap<Option<LocationId>, Vec<Location>>,
    ) -> Vec<LocationTreeNode> {
        children
            .remove(&parent)
            .unwrap_or_default()
            .into_iter()
            .map(|location| {
                let id = location.id;
                LocationTreeNode {
                    location: location.into(),
                    children: build(Some(id), children),
                }
            })
            .collect()
    }
    build(None, &mut children)
}

async fn find_in_reach(
    state: &AppState,
    tenant: TenantId,
    reach: &Reach,
    id: LocationId,
) -> Result<Location, AppError> {
    reach.check(id)?;
    repo::find(&state.pool, tenant, id)
        .await?
        .ok_or_else(location_not_found)
}

async fn show(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<LocationId>,
) -> Result<ApiResponse<LocationResponse>, AppError> {
    let reach = service::reach(&state.pool, &principal, Permission::View).await?;
    let location = find_in_reach(&state, principal.tenant_id, &reach, id).await?;
    Ok(ApiResponse::ok(location.into()))
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateLocationRequest>,
) -> Result<ApiResponse<LocationResponse>, AppError> {
    let location = service::create(&state.pool, &principal, body.into()).await?;
    Ok(ApiResponse::created(location.into()))
}

async fn update(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<LocationId>,
    Json(body): Json<UpdateLocationRequest>,
) -> Result<ApiResponse<LocationResponse>, AppError> {
    let location = service::update(&state.pool, &principal, id, body).await?;
    Ok(ApiResponse::ok(location.into()))
}

async fn remove(
    State(state): State<AppState>,
    principal: Principal,
    Path(id): Path<LocationId>,
) -> Result<NoContent, AppError> {
    service::delete(&state.pool, &principal, id).await?;
    Ok(NoContent)
}

/// LyHost keeps its hotels, rooms and rentals in step through this: 201 when
/// the location is new, 200 when it existed.
async fn upsert_by_ref(
    State(state): State<AppState>,
    principal: Principal,
    Path((source, kind, external_id)): Path<(String, String, String)>,
    Json(body): Json<UpsertLocationByRefRequest>,
) -> Result<ApiResponse<LocationResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let external = ExternalRef::new(&source, &kind, &external_id)?;
    let (location, created) =
        service::upsert_by_ref(&state.pool, &principal, external, body).await?;
    Ok(if created {
        ApiResponse::created(location.into())
    } else {
        ApiResponse::ok(location.into())
    })
}
