//! Restock: the preview of what a location would take from its source, and
//! the restock that posts a RESTOCK operation.

use std::collections::{HashMap, HashSet};

use rust_decimal::Decimal;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    catalog::{models::item::Item, repos::item as item_repo},
    locations::{models::location::Location, repos::location as location_repo},
    shared::{
        auth::{Permission, Principal},
        dto::NamedRef,
        error::{AppError, DomainError},
        ids::{ItemId, LocationId, TenantId},
        scope::{Scope, location_not_found},
    },
    stock::{
        models::{
            operation::{Balance, Operation, OperationType},
            operation_dto::{OperationLineRequest, PostOperationRequest},
            restock_dto::{RestockLine, RestockPreviewResponse, RestockRequest},
        },
        repos::{level as repo, operation as operation_repo},
        services::operation as operation_service,
    },
};

/// A restock that was created, or replayed from a stored idempotency key.
pub struct PostedRestock {
    pub created: bool,
    pub operation: Option<Operation>,
    pub balances: Vec<Balance>,
    pub lines: Vec<RestockLine>,
}

/// `GET /v1/locations/{id}/restock-preview`: what the location is short
/// of, and what its source could cover.
pub async fn preview(
    pool: &PgPool,
    principal: &Principal,
    id: LocationId,
) -> Result<RestockPreviewResponse, AppError> {
    let scope = principal.require(Permission::View)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let (destination, source) = resolve_restock_source(&mut tx, tenant, scope, id, None).await?;
    let lines = preview_lines(&mut tx, tenant, destination.id, source.id).await?;
    tx.commit().await?;
    Ok(RestockPreviewResponse {
        location: NamedRef {
            id: destination.id,
            name: destination.name,
        },
        source: NamedRef {
            id: source.id,
            name: source.name,
        },
        lines,
    })
}

pub async fn create(
    pool: &PgPool,
    principal: &Principal,
    id: LocationId,
    request: RestockRequest,
    idempotency_key: Option<String>,
) -> Result<PostedRestock, AppError> {
    let scope = principal.require(Permission::Move)?;
    if principal.is_service {
        return Err(AppError::Forbidden(
            "A service key may only post SALE operations".into(),
        ));
    }
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;

    if let Some(key) = &idempotency_key
        && let Some(operation) =
            operation_repo::find_by_idempotency_key(&mut *tx, tenant, key).await?
    {
        let posted = replay(&mut tx, tenant, scope, operation).await?;
        tx.commit().await?;
        return Ok(posted);
    }

    let (destination, source) =
        resolve_restock_source(&mut tx, tenant, scope, id, request.source_location_id).await?;

    let shortage_rows = repo::restock_line_rows(&mut *tx, tenant, destination.id).await?;
    let item_ids: Vec<Uuid> = shortage_rows.iter().map(|row| row.item_id).collect();
    repo::lock_stock_rows(&mut tx, tenant, &[destination.id, source.id], &item_ids).await?;
    let mut lines = preview_lines(&mut tx, tenant, destination.id, source.id).await?;
    // Only the items locked above: one that ran short since then waits for
    // the next restock.
    lines.retain(|line| item_ids.contains(&line.item.id.0));
    if lines.iter().all(|line| line.to_move <= Decimal::ZERO) {
        tx.commit().await?;
        return Ok(PostedRestock {
            created: false,
            operation: None,
            balances: Vec::new(),
            lines,
        });
    }

    let new = PostOperationRequest {
        kind: OperationType::Restock,
        reference_type: None,
        reference_id: None,
        note: None,
        lines: lines
            .iter()
            .filter(|line| line.to_move > Decimal::ZERO)
            .map(|line| OperationLineRequest {
                item_id: line.item.id,
                quantity: line.to_move,
                from_location_id: Some(source.id),
                to_location_id: Some(destination.id),
                unit_cost: None,
                reason: None,
            })
            .collect(),
    }
    .into_new(idempotency_key)?;
    let item_ids: HashSet<ItemId> = new.lines.iter().map(|line| line.item_id).collect();
    let mut items: HashMap<ItemId, Item> = HashMap::new();
    for id in &item_ids {
        if let Some(item) = item_repo::find(&mut *tx, tenant, *id).await? {
            items.insert(*id, item);
        }
    }
    let operation = Operation::create(tenant, principal.actor.clone(), new, &items)?;

    match operation_repo::insert(&mut *tx, &operation).await {
        Ok(()) => {}
        Err(error) if operation_service::is_idempotency_conflict(&error) => {
            let key = operation
                .idempotency_key
                .clone()
                .expect("the conflict is on the idempotency key");
            tx.rollback().await?;
            return replay_by_key(pool, tenant, scope, &key).await;
        }
        Err(error) => return Err(AppError::from(error)),
    }

    let operation = operation_service::apply_operation(&mut tx, tenant, &operation).await?;
    let balances = operation_service::balances(&mut tx, tenant, &operation).await?;
    let lines = preview_lines(&mut tx, tenant, destination.id, source.id).await?;
    tx.commit().await?;
    Ok(PostedRestock {
        created: true,
        operation: Some(operation),
        balances,
        lines,
    })
}

/// Resolves the destination and its source: the requested source, the
/// destination's restock source, or its parent. Both are share-locked.
async fn resolve_restock_source(
    db: &mut PgConnection,
    tenant: TenantId,
    scope: &Scope,
    id: LocationId,
    request_source: Option<LocationId>,
) -> Result<(Location, Location), AppError> {
    let reach = location_repo::reach(&mut *db, tenant, scope).await?;
    reach.check(id)?;
    let destination = location_repo::find(&mut *db, tenant, id)
        .await?
        .ok_or_else(location_not_found)?;
    let source_id = request_source
        .or(destination.restock_from_location_id)
        .or(destination.parent_id);
    let Some(source_id) = source_id else {
        return Err(AppError::Domain(DomainError::rule(
            "The location has no restock source",
        )));
    };
    if source_id == id {
        return Err(AppError::Domain(DomainError::rule(
            "The restock source cannot be the destination",
        )));
    }
    reach.check(source_id)?;
    let locked = location_repo::lock_active_many(&mut *db, tenant, &[id, source_id]).await?;
    let locked: HashSet<LocationId> = locked.into_iter().collect();
    if !locked.contains(&id) || !locked.contains(&source_id) {
        return Err(location_not_found());
    }
    let destination = location_repo::find(&mut *db, tenant, id)
        .await?
        .ok_or_else(location_not_found)?;
    let source = location_repo::find(&mut *db, tenant, source_id)
        .await?
        .ok_or_else(location_not_found)?;
    Ok((destination, source))
}

/// The stored operation for a key another request claimed: answer with it.
async fn replay_by_key(
    pool: &PgPool,
    tenant: TenantId,
    scope: &Scope,
    key: &str,
) -> Result<PostedRestock, AppError> {
    let mut tx = pool.begin().await?;
    let operation = operation_repo::find_by_idempotency_key(&mut *tx, tenant, key)
        .await?
        .ok_or_else(|| AppError::Internal("The idempotency key is already taken".into()))?;
    let posted = replay(&mut tx, tenant, scope, operation).await?;
    tx.commit().await?;
    Ok(posted)
}

async fn replay(
    db: &mut PgConnection,
    tenant: TenantId,
    scope: &Scope,
    operation: Operation,
) -> Result<PostedRestock, AppError> {
    if operation.kind != OperationType::Restock {
        return Err(AppError::conflict(
            "IDEMPOTENCY_KEY_TAKEN",
            "An operation with this Idempotency-Key exists",
        ));
    }
    let operation = operation_repo::with_lines(&mut *db, vec![operation])
        .await?
        .into_iter()
        .next()
        .expect("with_lines keeps the operation");
    let reach = location_repo::reach(&mut *db, tenant, scope).await?;
    for id in operation_service::touched_locations(&operation) {
        reach.check(id)?;
    }
    let balances = operation_service::balances(&mut *db, tenant, &operation).await?;
    let (destination, source) = restock_places(&operation)?;
    let lines = preview_lines(&mut *db, tenant, destination, source).await?;
    Ok(PostedRestock {
        created: false,
        operation: Some(operation),
        balances,
        lines,
    })
}

/// The destination and source a stored RESTOCK operation moved between.
fn restock_places(operation: &Operation) -> Result<(LocationId, LocationId), AppError> {
    let line = operation
        .lines
        .first()
        .ok_or_else(|| AppError::Internal("Restock operation has no lines".into()))?;
    let source = line
        .from_location_id
        .ok_or_else(|| AppError::Internal("Restock line has no source".into()))?;
    let destination = line
        .to_location_id
        .ok_or_else(|| AppError::Internal("Restock line has no destination".into()))?;
    Ok((destination, source))
}

async fn preview_lines(
    db: &mut PgConnection,
    tenant: TenantId,
    destination: LocationId,
    source: LocationId,
) -> Result<Vec<RestockLine>, sqlx::Error> {
    let rows = repo::restock_line_rows(&mut *db, tenant, destination).await?;
    let item_ids: Vec<Uuid> = rows.iter().map(|row| row.item_id).collect();
    let quantities = repo::quantities_at_location(&mut *db, tenant, source, &item_ids)
        .await?
        .into_iter()
        .collect::<HashMap<_, _>>();
    Ok(rows
        .into_iter()
        .map(|row| {
            let available = quantities
                .get(&row.item_id)
                .copied()
                .unwrap_or(Decimal::ZERO);
            let target_quantity = row
                .target_quantity
                .expect("the query only returns rows with a target");
            let shortage = target_quantity - row.quantity;
            let to_move = shortage.min(available);
            RestockLine {
                item: NamedRef {
                    id: ItemId(row.item_id),
                    name: row.item_name,
                },
                quantity: row.quantity,
                target_quantity,
                shortage,
                available,
                to_move,
            }
        })
        .collect())
}
