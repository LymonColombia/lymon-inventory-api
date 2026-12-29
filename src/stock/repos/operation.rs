//! SQL for `stock_operations` and their lines.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::PgExecutor;
use uuid::Uuid;

use crate::{
    shared::{
        actor::Actor,
        ids::{ItemId, LocationId, MovementId, OperationId, TenantId},
        pagination::PageRequest,
        scope::Reach,
    },
    stock::{
        models::movement::Movement,
        models::movement_type::MovementType,
        models::operation::{Operation, OperationType, Reference},
    },
};

// ---------------------------------------------------------------- rows

struct OperationRow {
    id: Uuid,
    tenant_id: Uuid,
    kind: String,
    reference_type: Option<String>,
    reference_id: Option<String>,
    note: Option<String>,
    idempotency_key: Option<String>,
    actor_id: Uuid,
    actor_email: String,
    created_at: DateTime<Utc>,
}

impl OperationRow {
    fn into_operation(self) -> Result<Operation, sqlx::Error> {
        let reference = match (self.reference_type, self.reference_id) {
            (Some(kind), Some(id)) => Some(Reference { kind, id }),
            _ => None,
        };
        Ok(Operation {
            id: OperationId(self.id),
            tenant_id: TenantId(self.tenant_id),
            kind: parse_operation_type(&self.kind)?,
            reference,
            note: self.note,
            idempotency_key: self.idempotency_key,
            actor: Actor {
                id: self.actor_id,
                email: self.actor_email,
            },
            lines: Vec::new(),
            created_at: self.created_at,
        })
    }
}

struct MovementRow {
    id: Uuid,
    operation_id: Uuid,
    item_id: Uuid,
    kind: String,
    quantity: Decimal,
    from_location_id: Option<Uuid>,
    to_location_id: Option<Uuid>,
    unit_cost: Option<Decimal>,
    unit_price: Option<Decimal>,
    reason: Option<String>,
}

impl MovementRow {
    fn into_movement(self) -> Result<Movement, sqlx::Error> {
        Ok(Movement {
            id: MovementId(self.id),
            item_id: ItemId(self.item_id),
            kind: parse_movement_type(&self.kind)?,
            quantity: self.quantity,
            from_location_id: self.from_location_id.map(LocationId),
            to_location_id: self.to_location_id.map(LocationId),
            unit_cost: self.unit_cost,
            unit_price: self.unit_price,
            reason: self.reason,
        })
    }
}

fn parse_operation_type(value: &str) -> Result<OperationType, sqlx::Error> {
    OperationType::parse(value).map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

fn parse_movement_type(value: &str) -> Result<MovementType, sqlx::Error> {
    MovementType::parse(value).map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

// ---------------------------------------------------------------- filters

/// Filters for [`list`]; `None` means "any".
#[derive(Debug, Default)]
pub struct OperationFilter {
    pub kind: Option<OperationType>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

// ---------------------------------------------------------------- reads

/// The operation with this id. Its lines are loaded by [`load_lines`].
pub async fn find_by_id(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: OperationId,
) -> Result<Option<Operation>, sqlx::Error> {
    let row = sqlx::query_as!(
        OperationRow,
        "SELECT id, tenant_id, type AS kind, reference_type, reference_id, note,
                idempotency_key, actor_id, actor_email, created_at
         FROM stock_operations
         WHERE tenant_id = $1 AND id = $2",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?;
    match row {
        Some(row) => Ok(Some(row.into_operation()?)),
        None => Ok(None),
    }
}

/// The operation with this idempotency key. Its lines are loaded by
/// [`load_lines`].
pub async fn find_by_idempotency_key(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    key: &str,
) -> Result<Option<Operation>, sqlx::Error> {
    let row = sqlx::query_as!(
        OperationRow,
        "SELECT id, tenant_id, type AS kind, reference_type, reference_id, note,
                idempotency_key, actor_id, actor_email, created_at
         FROM stock_operations
         WHERE tenant_id = $1 AND idempotency_key = $2",
        tenant.0,
        key,
    )
    .fetch_optional(db)
    .await?;
    match row {
        Some(row) => Ok(Some(row.into_operation()?)),
        None => Ok(None),
    }
}

/// One page of the operations the caller can see, ordered by
/// `created_at DESC, id`.
pub async fn list(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    reach: &Reach,
    filter: &OperationFilter,
    page: PageRequest,
) -> Result<(Vec<Operation>, u64), sqlx::Error> {
    let reached = reach.ids();
    let rows = sqlx::query_as!(
        OperationRow,
        r#"SELECT id, tenant_id, type AS kind, reference_type, reference_id, note,
                   idempotency_key, actor_id, actor_email, created_at
            FROM stock_operations o
            WHERE o.tenant_id = $1
              AND ($2::text IS NULL OR o.type = $2)
              AND ($3::text IS NULL OR o.reference_type = $3)
              AND ($4::text IS NULL OR o.reference_id = $4)
              AND ($5::timestamptz IS NULL OR o.created_at >= $5)
              AND ($6::timestamptz IS NULL OR o.created_at <= $6)
              AND EXISTS (
                  SELECT 1 FROM stock_movements m
                  WHERE m.operation_id = o.id
                    AND ($7::uuid[] IS NULL
                         OR m.from_location_id = ANY($7)
                         OR m.to_location_id = ANY($7))
              )
            ORDER BY o.created_at DESC, o.id
            LIMIT $8 OFFSET $9"#,
        tenant.0,
        filter.kind.map(|kind| kind.as_str()),
        filter.reference_type.as_deref(),
        filter.reference_id.as_deref(),
        filter.from,
        filter.to,
        reached.as_deref(),
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total: u64 = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
            FROM stock_operations o
            WHERE o.tenant_id = $1
              AND ($2::text IS NULL OR o.type = $2)
              AND ($3::text IS NULL OR o.reference_type = $3)
              AND ($4::text IS NULL OR o.reference_id = $4)
              AND ($5::timestamptz IS NULL OR o.created_at >= $5)
              AND ($6::timestamptz IS NULL OR o.created_at <= $6)
              AND EXISTS (
                  SELECT 1 FROM stock_movements m
                  WHERE m.operation_id = o.id
                    AND ($7::uuid[] IS NULL
                         OR m.from_location_id = ANY($7)
                         OR m.to_location_id = ANY($7))
              )"#,
        tenant.0,
        filter.kind.map(|kind| kind.as_str()),
        filter.reference_type.as_deref(),
        filter.reference_id.as_deref(),
        filter.from,
        filter.to,
        reached.as_deref(),
    )
    .fetch_one(db)
    .await?
    .try_into()
    .map_err(|_| sqlx::Error::InvalidArgument("count does not fit u64".into()))?;
    let operations = rows
        .into_iter()
        .map(|row| row.into_operation())
        .collect::<Result<Vec<_>, _>>()?;
    Ok((operations, total))
}

/// The lines of the given operations, one query, ordered by movement id.
/// Each entry is the operation's id and its line.
pub async fn load_lines(
    db: impl PgExecutor<'_>,
    ids: &[OperationId],
) -> Result<Vec<(OperationId, Movement)>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let operation_ids: Vec<Uuid> = ids.iter().map(|id| id.0).collect();
    let rows = sqlx::query_as!(
        MovementRow,
        "SELECT id, operation_id, item_id, type AS kind, quantity, from_location_id,
                to_location_id, unit_cost, unit_price, reason
         FROM stock_movements
         WHERE operation_id = ANY($1)
         ORDER BY id",
        &operation_ids,
    )
    .fetch_all(db)
    .await?;
    let mut movements = Vec::new();
    for row in rows {
        let operation_id = OperationId(row.operation_id);
        movements.push((operation_id, row.into_movement()?));
    }
    Ok(movements)
}

/// Attaches the lines of the given operations, in one query for all of them.
pub async fn with_lines(
    db: impl PgExecutor<'_>,
    operations: Vec<Operation>,
) -> Result<Vec<Operation>, sqlx::Error> {
    if operations.is_empty() {
        return Ok(operations);
    }
    let ids: Vec<OperationId> = operations.iter().map(|operation| operation.id).collect();
    let movements = load_lines(db, &ids).await?;
    let mut by_operation: HashMap<OperationId, Vec<Movement>> = HashMap::new();
    for (operation_id, movement) in movements {
        by_operation.entry(operation_id).or_default().push(movement);
    }
    Ok(operations
        .into_iter()
        .map(|mut operation| {
            operation.lines = by_operation.remove(&operation.id).unwrap_or_default();
            operation
        })
        .collect())
}

// ---------------------------------------------------------------- writes

/// Inserts the operation header.
pub async fn insert(db: impl PgExecutor<'_>, operation: &Operation) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO stock_operations
             (id, tenant_id, type, reference_type, reference_id, note, idempotency_key,
              actor_id, actor_email, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        operation.id.0,
        operation.tenant_id.0,
        operation.kind.as_str(),
        operation.reference.as_ref().map(|r| r.kind.as_str()),
        operation.reference.as_ref().map(|r| r.id.as_str()),
        operation.note.as_deref(),
        operation.idempotency_key.as_deref(),
        operation.actor.id,
        operation.actor.email,
        operation.created_at,
    )
    .execute(db)
    .await?;
    Ok(())
}
