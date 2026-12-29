//! SQL for `stock_movements`.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::{
    shared::{
        ids::{ItemId, LocationId, MovementId, OperationId, TenantId},
        pagination::PageRequest,
        scope::Reach,
    },
    stock::{
        models::movement::Movement,
        models::movement_type::MovementType,
        models::operation::{Operation, OperationType},
    },
};

// ---------------------------------------------------------------- views

/// A movement with the type of the operation it belongs to, and the
/// operation's id and the movement's own creation time, as the response DTOs
/// need.
pub struct MovementView {
    pub movement: Movement,
    pub operation_id: OperationId,
    pub operation_type: OperationType,
    pub created_at: DateTime<Utc>,
}

/// Filters for [`list`]; `None` means "any".
#[derive(Debug, Default)]
pub struct MovementFilter {
    pub item_id: Option<ItemId>,
    /// Movements into or out of this location.
    pub location_id: Option<LocationId>,
    pub kind: Option<MovementType>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

// ---------------------------------------------------------------- reads

/// One page of the movements the caller can see, ordered by
/// `created_at DESC, id`.
pub async fn list(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    reach: &Reach,
    filter: &MovementFilter,
    page: PageRequest,
) -> Result<(Vec<MovementView>, u64), sqlx::Error> {
    let reached = reach.ids();
    let rows = sqlx::query_as!(
        MovementViewRow,
        r#"SELECT m.id, m.operation_id, o.type AS operation_type, m.type AS kind, m.item_id, m.quantity,
                   m.from_location_id, m.to_location_id, m.unit_cost, m.unit_price, m.reason,
                   m.created_at
            FROM stock_movements m
            JOIN stock_operations o
              ON o.id = m.operation_id AND o.tenant_id = m.tenant_id
            WHERE m.tenant_id = $1
              AND ($2::uuid IS NULL OR m.item_id = $2)
              AND ($3::uuid IS NULL OR m.from_location_id = $3 OR m.to_location_id = $3)
              AND ($4::text IS NULL OR m.type = $4)
              AND ($5::timestamptz IS NULL OR m.created_at >= $5)
              AND ($6::timestamptz IS NULL OR m.created_at <= $6)
              AND ($7::uuid[] IS NULL
                   OR m.from_location_id = ANY($7)
                   OR m.to_location_id = ANY($7))
            ORDER BY m.created_at DESC, m.id
            LIMIT $8 OFFSET $9"#,
        tenant.0,
        filter.item_id.map(|id| id.0),
        filter.location_id.map(|id| id.0),
        filter.kind.map(|kind| kind.as_str()),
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
            FROM stock_movements m
            JOIN stock_operations o
              ON o.id = m.operation_id AND o.tenant_id = m.tenant_id
            WHERE m.tenant_id = $1
              AND ($2::uuid IS NULL OR m.item_id = $2)
              AND ($3::uuid IS NULL OR m.from_location_id = $3 OR m.to_location_id = $3)
              AND ($4::text IS NULL OR m.type = $4)
              AND ($5::timestamptz IS NULL OR m.created_at >= $5)
              AND ($6::timestamptz IS NULL OR m.created_at <= $6)
              AND ($7::uuid[] IS NULL
                   OR m.from_location_id = ANY($7)
                   OR m.to_location_id = ANY($7))"#,
        tenant.0,
        filter.item_id.map(|id| id.0),
        filter.location_id.map(|id| id.0),
        filter.kind.map(|kind| kind.as_str()),
        filter.from,
        filter.to,
        reached.as_deref(),
    )
    .fetch_one(db)
    .await?
    .try_into()
    .map_err(|_| sqlx::Error::InvalidArgument("count does not fit u64".into()))?;
    let views = rows
        .into_iter()
        .map(|row| row.into_view())
        .collect::<Result<Vec<_>, _>>()?;
    Ok((views, total))
}

struct MovementViewRow {
    id: Uuid,
    operation_id: Uuid,
    operation_type: String,
    kind: String,
    item_id: Uuid,
    quantity: Decimal,
    from_location_id: Option<Uuid>,
    to_location_id: Option<Uuid>,
    unit_cost: Option<Decimal>,
    unit_price: Option<Decimal>,
    reason: Option<String>,
    created_at: DateTime<Utc>,
}

impl MovementViewRow {
    fn into_view(self) -> Result<MovementView, sqlx::Error> {
        Ok(MovementView {
            movement: Movement {
                id: MovementId(self.id),
                item_id: ItemId(self.item_id),
                kind: parse_movement_type(&self.kind)?,
                quantity: self.quantity,
                from_location_id: self.from_location_id.map(LocationId),
                to_location_id: self.to_location_id.map(LocationId),
                unit_cost: self.unit_cost,
                unit_price: self.unit_price,
                reason: self.reason,
            },
            operation_id: OperationId(self.operation_id),
            operation_type: parse_operation_type(&self.operation_type)?,
            created_at: self.created_at,
        })
    }
}

fn parse_movement_type(value: &str) -> Result<MovementType, sqlx::Error> {
    MovementType::parse(value).map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

fn parse_operation_type(value: &str) -> Result<OperationType, sqlx::Error> {
    OperationType::parse(value).map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

// ---------------------------------------------------------------- writes

/// Inserts one row per operation line, in line order. A transfer keeps its
/// origin and destination on the same row, as the model and the ledger's
/// direction check expect.
pub async fn insert(db: &mut PgConnection, operation: &Operation) -> Result<(), sqlx::Error> {
    for line in &operation.lines {
        sqlx::query!(
            "INSERT INTO stock_movements
             (id, operation_id, tenant_id, item_id, type, quantity, from_location_id,
              to_location_id, unit_cost, unit_price, reason, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
            MovementId::new().0,
            operation.id.0,
            operation.tenant_id.0,
            line.item_id.0,
            line.kind.as_str(),
            line.quantity,
            line.from_location_id.map(|id| id.0),
            line.to_location_id.map(|id| id.0),
            line.unit_cost,
            line.unit_price,
            line.reason.as_deref(),
            operation.created_at,
        )
        .execute(&mut *db)
        .await?;
    }
    Ok(())
}
