//! Posting operations: the core transaction.

use std::collections::{BTreeSet, HashMap, HashSet};

use rust_decimal::Decimal;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    catalog::models::item::Item,
    catalog::repos::item as item_repo,
    locations::repos::location as location_repo,
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        ids::{ItemId, LocationId, TenantId},
        scope::{Scope, location_not_found},
    },
    stock::{
        models::{
            operation::{Balance, Operation, OperationType},
            operation_dto::PostOperationRequest,
        },
        repos::{movement as movement_repo, operation as operation_repo},
        services::low_stock,
    },
};

/// A posted operation with the balances of the pairs it touched, and
/// whether this call created it: a replay of an existing idempotency key
/// answers 200, not 201.
pub struct PostedOperation {
    pub operation: Operation,
    pub balances: Vec<Balance>,
    pub created: bool,
}

pub async fn create(
    pool: &PgPool,
    principal: &Principal,
    request: PostOperationRequest,
    idempotency_key: Option<String>,
) -> Result<PostedOperation, AppError> {
    let scope = principal.require(Permission::Move)?;
    if principal.is_service && request.kind != OperationType::Sale {
        return Err(AppError::Forbidden(
            "A service key may only post SALE operations".into(),
        ));
    }
    let new = request.into_new(idempotency_key)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;

    // A repeated idempotency key answers with the stored operation, but only
    // when the caller reaches every location it touched: the key is chosen by
    // the client, so another scope must not read the operation through it.
    if let Some(key) = &new.idempotency_key
        && let Some(operation) =
            operation_repo::find_by_idempotency_key(&mut *tx, tenant, key).await?
    {
        let operation = operation_repo::with_lines(&mut *tx, vec![operation])
            .await?
            .into_iter()
            .next()
            .expect("with_lines keeps the operation");
        for id in touched_locations(&operation) {
            reach.check(id)?;
        }
        let balances = balances(&mut tx, tenant, &operation).await?;
        tx.commit().await?;
        return Ok(PostedOperation {
            operation,
            balances,
            created: false,
        });
    }

    // The locations the lines use must be in the caller's reach and exist.
    let location_ids: Vec<LocationId> = new
        .lines
        .iter()
        .flat_map(|line| {
            [line.from_location_id, line.to_location_id]
                .into_iter()
                .flatten()
        })
        .collect();
    for id in &location_ids {
        reach.check(*id)?;
    }
    let locked = location_repo::lock_active_many(&mut *tx, tenant, &location_ids).await?;
    let locked: HashSet<LocationId> = locked.into_iter().collect();
    if location_ids.iter().any(|id| !locked.contains(id)) {
        return Err(location_not_found());
    }

    // Items are read, not locked: the stock rows are the only locks the
    // operation takes, in (item, location) order below.
    let item_ids: BTreeSet<ItemId> = new.lines.iter().map(|line| line.item_id).collect();
    let mut items: HashMap<ItemId, Item> = HashMap::new();
    for id in &item_ids {
        if let Some(item) = item_repo::find(&mut *tx, tenant, *id).await? {
            items.insert(*id, item);
        }
    }

    let operation = Operation::create(tenant, principal.actor.clone(), new, &items)?;

    // The key is claimed before any stock moves, so a race on the same key
    // is cheap and cannot half-apply.
    match operation_repo::insert(&mut *tx, &operation).await {
        Ok(()) => {}
        Err(error) if is_idempotency_conflict(&error) => {
            tx.rollback().await?;
            let key = operation
                .idempotency_key
                .clone()
                .expect("the conflict is on the idempotency key");
            return replay(pool, tenant, scope, &key).await;
        }
        Err(error) => return Err(AppError::from(error)),
    }

    let operation = apply_operation(&mut tx, tenant, &operation).await?;
    let balances = balances(&mut tx, tenant, &operation).await?;
    tx.commit().await?;
    Ok(PostedOperation {
        operation,
        balances,
        created: true,
    })
}

/// The stored operation for a key another request claimed: answer with it.
async fn replay(
    pool: &PgPool,
    tenant: TenantId,
    scope: &Scope,
    key: &str,
) -> Result<PostedOperation, AppError> {
    let mut tx = pool.begin().await?;
    let operation = operation_repo::find_by_idempotency_key(&mut *tx, tenant, key)
        .await?
        .ok_or_else(|| AppError::Internal("The idempotency key is already taken".into()))?;
    let operation = operation_repo::with_lines(&mut *tx, vec![operation])
        .await?
        .into_iter()
        .next()
        .expect("with_lines keeps the operation");
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    for id in touched_locations(&operation) {
        reach.check(id)?;
    }
    let balances = balances(&mut tx, tenant, &operation).await?;
    tx.commit().await?;
    Ok(PostedOperation {
        operation,
        balances,
        created: false,
    })
}

/// Every location the operation's lines touch, without repeats.
pub(crate) fn touched_locations(operation: &Operation) -> BTreeSet<LocationId> {
    operation
        .lines
        .iter()
        .flat_map(|line| [line.from_location_id, line.to_location_id])
        .flatten()
        .collect()
}

/// The current balance of every (item, location) pair the operation touched.
pub(crate) async fn balances(
    db: &mut PgConnection,
    tenant: TenantId,
    operation: &Operation,
) -> Result<Vec<Balance>, sqlx::Error> {
    let mut pairs: BTreeSet<(ItemId, LocationId)> = BTreeSet::new();
    for line in &operation.lines {
        if let Some(from) = line.from_location_id {
            pairs.insert((line.item_id, from));
        }
        if let Some(to) = line.to_location_id {
            pairs.insert((line.item_id, to));
        }
    }
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    let item_ids: Vec<Uuid> = pairs
        .iter()
        .map(|(item_id, _)| item_id.0)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let location_ids: Vec<Uuid> = pairs
        .iter()
        .map(|(_, location_id)| location_id.0)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let rows = sqlx::query_as!(
        BalanceRow,
        "SELECT item_id, location_id, quantity
         FROM stock_levels
         WHERE tenant_id = $1 AND item_id = ANY($2) AND location_id = ANY($3)",
        tenant.0,
        &item_ids,
        &location_ids,
    )
    .fetch_all(db)
    .await?;
    let mut quantities: HashMap<(Uuid, Uuid), Decimal> = HashMap::new();
    for row in rows {
        quantities.insert((row.item_id, row.location_id), row.quantity);
    }
    Ok(pairs
        .into_iter()
        .map(|(item_id, location_id)| Balance {
            item_id,
            location_id,
            quantity: quantities
                .get(&(item_id.0, location_id.0))
                .copied()
                .unwrap_or(Decimal::ZERO),
        })
        .collect())
}

struct BalanceRow {
    item_id: Uuid,
    location_id: Uuid,
    quantity: Decimal,
}

pub(crate) fn is_idempotency_conflict(error: &sqlx::Error) -> bool {
    match error.as_database_error() {
        Some(db) => {
            db.code().as_deref() == Some("23505")
                && db
                    .constraint()
                    .is_some_and(|constraint| constraint == "stock_operations_idempotency_key")
        }
        None => false,
    }
}

pub(crate) async fn apply_operation(
    db: &mut PgConnection,
    tenant: TenantId,
    operation: &Operation,
) -> Result<Operation, AppError> {
    let mut deltas: Vec<(ItemId, LocationId, Decimal, usize)> = Vec::new();
    for (index, line) in operation.lines.iter().enumerate() {
        if let Some(from) = line.from_location_id {
            deltas.push((line.item_id, from, -line.quantity, index));
        }
        if let Some(to) = line.to_location_id {
            deltas.push((line.item_id, to, line.quantity, index));
        }
    }
    deltas.sort_by_key(|delta| (delta.0, delta.1));
    apply_deltas(db, tenant, &deltas).await?;
    movement_repo::insert(db, operation).await?;
    low_stock::record_crossings(&mut *db, tenant, operation).await?;
    // Read the operation back so the first answer and a replay are the same
    // stored rows: the header's timestamp loses its nanoseconds in Postgres.
    let stored = operation_repo::find_by_id(&mut *db, tenant, operation.id)
        .await?
        .expect("the operation was just inserted");
    Ok(operation_repo::with_lines(&mut *db, vec![stored])
        .await?
        .into_iter()
        .next()
        .expect("with_lines keeps the operation"))
}

async fn apply_deltas(
    db: &mut PgConnection,
    tenant: TenantId,
    deltas: &[(ItemId, LocationId, Decimal, usize)],
) -> Result<(), AppError> {
    for (item_id, location_id, quantity, line) in deltas {
        if *quantity < Decimal::ZERO {
            let result = sqlx::query!(
                "UPDATE stock_levels
                 SET quantity = quantity - $4, updated_at = now()
                 WHERE tenant_id = $1 AND item_id = $2 AND location_id = $3 AND quantity >= $4",
                tenant.0,
                item_id.0,
                location_id.0,
                -quantity,
            )
            .execute(&mut *db)
            .await?;
            if result.rows_affected() == 0 {
                return Err(AppError::InsufficientStock { line: *line });
            }
        } else {
            sqlx::query!(
                "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity)
                 VALUES ($1, $2, $3, $4)
                 ON CONFLICT (item_id, location_id) DO UPDATE
                 SET quantity = stock_levels.quantity + excluded.quantity, updated_at = now()",
                tenant.0,
                item_id.0,
                location_id.0,
                *quantity,
            )
            .execute(&mut *db)
            .await?;
        }
    }
    Ok(())
}
