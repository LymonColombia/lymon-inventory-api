//! SQL for `stock_levels`: how much of each item is in each location.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::{
    shared::{
        ids::{ItemId, LocationId, TenantId},
        pagination::PageRequest,
        scope::Reach,
    },
    stock::models::level::StockLevel,
};

/// A stock level with the item and location names `StockLevelResponse` shows.
#[derive(Debug, Clone)]
pub struct LevelView {
    pub level: StockLevel,
    pub item_name: String,
    pub location_name: String,
}

struct ViewRow {
    tenant_id: Uuid,
    item_id: Uuid,
    location_id: Uuid,
    quantity: Decimal,
    min_stock: Option<Decimal>,
    target_quantity: Option<Decimal>,
    updated_at: DateTime<Utc>,
    item_name: String,
    location_name: String,
}

impl From<ViewRow> for LevelView {
    fn from(row: ViewRow) -> Self {
        Self {
            level: StockLevel {
                tenant_id: TenantId(row.tenant_id),
                item_id: ItemId(row.item_id),
                location_id: LocationId(row.location_id),
                quantity: row.quantity,
                min_stock: row.min_stock,
                target_quantity: row.target_quantity,
                updated_at: row.updated_at,
            },
            item_name: row.item_name,
            location_name: row.location_name,
        }
    }
}

/// One page of where the item is, in the locations the caller reaches, by
/// location name. Locations that are deleted don't show.
pub async fn list_for_item(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    item: ItemId,
    reach: &Reach,
    page: PageRequest,
) -> Result<(Vec<LevelView>, u64), sqlx::Error> {
    let reached = reach.ids();
    let rows = sqlx::query_as!(
        ViewRow,
        "SELECT s.tenant_id, s.item_id, s.location_id, s.quantity, s.min_stock,
                s.target_quantity, s.updated_at, i.name AS item_name, l.name AS location_name
         FROM stock_levels s
         JOIN items i ON i.tenant_id = s.tenant_id AND i.id = s.item_id
         JOIN locations l ON l.tenant_id = s.tenant_id AND l.id = s.location_id
         WHERE s.tenant_id = $1 AND s.item_id = $2 AND l.deleted_at IS NULL
           AND ($3::uuid[] IS NULL OR s.location_id = ANY($3))
         ORDER BY lower(l.name), l.id
         LIMIT $4 OFFSET $5",
        tenant.0,
        item.0,
        reached.as_deref(),
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
         FROM stock_levels s
         JOIN locations l ON l.tenant_id = s.tenant_id AND l.id = s.location_id
         WHERE s.tenant_id = $1 AND s.item_id = $2 AND l.deleted_at IS NULL
           AND ($3::uuid[] IS NULL OR s.location_id = ANY($3))"#,
        tenant.0,
        item.0,
        reached.as_deref(),
    )
    .fetch_one(db)
    .await?;
    Ok((
        rows.into_iter().map(LevelView::from).collect(),
        total.try_into().unwrap_or(0),
    ))
}

/// One page of the stock of a location, without its subtree, by item name.
pub async fn list_for_location(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    location: LocationId,
    page: PageRequest,
) -> Result<(Vec<LevelView>, u64), sqlx::Error> {
    let rows = sqlx::query_as!(
        ViewRow,
        "SELECT s.tenant_id, s.item_id, s.location_id, s.quantity, s.min_stock,
                s.target_quantity, s.updated_at, i.name AS item_name, l.name AS location_name
         FROM stock_levels s
         JOIN items i ON i.tenant_id = s.tenant_id AND i.id = s.item_id
         JOIN locations l ON l.tenant_id = s.tenant_id AND l.id = s.location_id
         WHERE s.tenant_id = $1 AND s.location_id = $2 AND l.deleted_at IS NULL
         ORDER BY lower(i.name), s.item_id
         LIMIT $3 OFFSET $4",
        tenant.0,
        location.0,
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
         FROM stock_levels s
         JOIN locations l ON l.tenant_id = s.tenant_id AND l.id = s.location_id
         WHERE s.tenant_id = $1 AND s.location_id = $2 AND l.deleted_at IS NULL"#,
        tenant.0,
        location.0,
    )
    .fetch_one(db)
    .await?;
    Ok((
        rows.into_iter().map(LevelView::from).collect(),
        total.try_into().unwrap_or(0),
    ))
}

struct SubtreeRow {
    item_id: Uuid,
    quantity: Decimal,
    target_quantity: Option<Decimal>,
    updated_at: DateTime<Utc>,
    item_name: String,
    location_name: String,
}

/// One page of the summed stock of a location and every active location
/// below it, grouped by item and ordered by item name.
pub async fn list_for_location_subtree(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    location: LocationId,
    page: PageRequest,
) -> Result<(Vec<LevelView>, u64), sqlx::Error> {
    let rows = sqlx::query_as!(
        SubtreeRow,
        r#"WITH RECURSIVE tree AS (
               SELECT id FROM locations
               WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL
               UNION
               SELECT l.id FROM locations l
               JOIN tree t ON l.parent_id = t.id
               WHERE l.tenant_id = $1 AND l.deleted_at IS NULL
           )
           SELECT s.item_id, SUM(s.quantity) AS "quantity!",
                  SUM(s.target_quantity) AS "target_quantity?",
                  MAX(s.updated_at) AS "updated_at!",
                  i.name AS item_name, root.name AS location_name
           FROM stock_levels s
           JOIN tree t ON t.id = s.location_id
           JOIN items i ON i.tenant_id = s.tenant_id AND i.id = s.item_id
           CROSS JOIN (
               SELECT name FROM locations WHERE tenant_id = $1 AND id = $2
           ) root
           WHERE s.tenant_id = $1
           GROUP BY s.item_id, i.name, root.name
           ORDER BY lower(i.name), s.item_id
           LIMIT $3 OFFSET $4"#,
        tenant.0,
        location.0,
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"WITH RECURSIVE tree AS (
               SELECT id FROM locations
               WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL
               UNION
               SELECT l.id FROM locations l
               JOIN tree t ON l.parent_id = t.id
               WHERE l.tenant_id = $1 AND l.deleted_at IS NULL
           )
           SELECT count(DISTINCT s.item_id) AS "count!"
           FROM stock_levels s
           JOIN tree t ON t.id = s.location_id
           WHERE s.tenant_id = $1"#,
        tenant.0,
        location.0,
    )
    .fetch_one(db)
    .await?;
    let views = rows
        .into_iter()
        .map(|row| LevelView {
            level: StockLevel {
                tenant_id: tenant,
                item_id: ItemId(row.item_id),
                location_id: location,
                quantity: row.quantity,
                min_stock: None,
                target_quantity: row.target_quantity,
                updated_at: row.updated_at,
            },
            item_name: row.item_name,
            location_name: row.location_name,
        })
        .collect();
    Ok((views, total.try_into().unwrap_or(0)))
}

/// A requested threshold pair: `(item_id, min_stock, target_quantity)`.
pub type ThresholdPair = (ItemId, Option<Decimal>, Option<Decimal>);

/// The levels at one location for the given items, locked until the
/// transaction ends, ordered by item id.
pub async fn lock_levels_at_location(
    db: &mut PgConnection,
    tenant: TenantId,
    location: LocationId,
    item_ids: &[Uuid],
) -> Result<Vec<StockLevel>, sqlx::Error> {
    if item_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as!(
        LevelRow,
        "SELECT item_id, quantity, min_stock, target_quantity, updated_at
         FROM stock_levels
         WHERE tenant_id = $1 AND location_id = $2 AND item_id = ANY($3)
         ORDER BY item_id
         FOR UPDATE",
        tenant.0,
        location.0,
        item_ids,
    )
    .fetch_all(&mut *db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| StockLevel {
            tenant_id: tenant,
            item_id: ItemId(row.item_id),
            location_id: location,
            quantity: row.quantity,
            min_stock: row.min_stock,
            target_quantity: row.target_quantity,
            updated_at: row.updated_at,
        })
        .collect())
}

struct LevelRow {
    item_id: Uuid,
    quantity: Decimal,
    min_stock: Option<Decimal>,
    target_quantity: Option<Decimal>,
    updated_at: DateTime<Utc>,
}

/// Upserts thresholds for the given items at one location. `quantity` is
/// never touched: an existing row keeps its quantity, a new row gets 0.
/// Returns the resulting levels, in the order of `pairs`.
pub async fn upsert_thresholds(
    db: &mut PgConnection,
    tenant: TenantId,
    location_id: LocationId,
    pairs: &[ThresholdPair],
) -> Result<Vec<StockLevel>, sqlx::Error> {
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    for (item_id, min_stock, target_quantity) in pairs {
        sqlx::query!(
            "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity, min_stock, target_quantity)
             VALUES ($1, $2, $3, 0, $4, $5)
             ON CONFLICT (item_id, location_id) DO UPDATE
             SET min_stock = EXCLUDED.min_stock,
                 target_quantity = EXCLUDED.target_quantity,
                 updated_at = CASE WHEN stock_levels.min_stock IS DISTINCT FROM EXCLUDED.min_stock
                                        OR stock_levels.target_quantity IS DISTINCT FROM EXCLUDED.target_quantity
                                    THEN now() ELSE stock_levels.updated_at END",
            tenant.0,
            item_id.0,
            location_id.0,
            *min_stock,
            *target_quantity,
        )
        .execute(&mut *db)
        .await?;
    }
    let item_ids: Vec<Uuid> = pairs.iter().map(|(item_id, _, _)| item_id.0).collect();
    let rows = sqlx::query_as!(
        LevelRow,
        "SELECT item_id, quantity, min_stock, target_quantity, updated_at
         FROM stock_levels
         WHERE tenant_id = $1 AND location_id = $2 AND item_id = ANY($3)",
        tenant.0,
        location_id.0,
        &item_ids,
    )
    .fetch_all(&mut *db)
    .await?;
    Ok(pairs
        .iter()
        .map(|(item_id, _, _)| {
            let row = rows
                .iter()
                .find(|row| row.item_id == item_id.0)
                .expect("the upsert created the row");
            StockLevel {
                tenant_id: tenant,
                item_id: *item_id,
                location_id,
                quantity: row.quantity,
                min_stock: row.min_stock,
                target_quantity: row.target_quantity,
                updated_at: row.updated_at,
            }
        })
        .collect())
}

/// One item the location is short of: `target_quantity` above `quantity`.
pub struct RestockLineRow {
    pub item_id: Uuid,
    pub quantity: Decimal,
    pub target_quantity: Option<Decimal>,
    pub item_name: String,
}

/// The active, non-deleted items the location is short of.
pub async fn restock_line_rows(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    location_id: LocationId,
) -> Result<Vec<RestockLineRow>, sqlx::Error> {
    let rows = sqlx::query_as!(
        RestockLineRow,
        "SELECT s.item_id, s.quantity, s.target_quantity, i.name AS item_name
         FROM stock_levels s
         JOIN items i ON i.tenant_id = s.tenant_id AND i.id = s.item_id
         WHERE s.tenant_id = $1 AND s.location_id = $2
           AND s.target_quantity IS NOT NULL AND s.target_quantity > s.quantity
           AND i.deleted_at IS NULL AND i.is_active
         ORDER BY lower(i.name), s.item_id",
        tenant.0,
        location_id.0,
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().collect())
}

pub async fn quantities_at_location(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    location_id: LocationId,
    item_ids: &[Uuid],
) -> Result<Vec<(Uuid, Decimal)>, sqlx::Error> {
    if item_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as!(
        QuantityRow,
        "SELECT item_id, quantity
         FROM stock_levels
         WHERE tenant_id = $1 AND location_id = $2 AND item_id = ANY($3)",
        tenant.0,
        location_id.0,
        item_ids,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.item_id, row.quantity))
        .collect())
}

struct QuantityRow {
    item_id: Uuid,
    quantity: Decimal,
}

pub async fn positive_quantities_at_location(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    location_id: LocationId,
) -> Result<Vec<(Uuid, Decimal)>, sqlx::Error> {
    let rows = sqlx::query_as!(
        QuantityRow,
        "SELECT item_id, quantity
         FROM stock_levels
         WHERE tenant_id = $1 AND location_id = $2 AND quantity > 0
         ORDER BY item_id",
        tenant.0,
        location_id.0,
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.item_id, row.quantity))
        .collect())
}

/// Locks the existing stock rows of these items at these locations, in
/// `(item_id, location_id)` order, so a restock sees and keeps its stock.
pub async fn lock_stock_rows(
    db: &mut PgConnection,
    tenant: TenantId,
    location_ids: &[LocationId],
    item_ids: &[Uuid],
) -> Result<(), sqlx::Error> {
    if location_ids.is_empty() || item_ids.is_empty() {
        return Ok(());
    }
    let location_ids: Vec<Uuid> = location_ids.iter().map(|id| id.0).collect();
    sqlx::query_scalar!(
        "SELECT item_id
         FROM stock_levels
         WHERE tenant_id = $1 AND location_id = ANY($2) AND item_id = ANY($3)
         ORDER BY item_id, location_id
         FOR UPDATE",
        tenant.0,
        &location_ids,
        item_ids,
    )
    .fetch_all(&mut *db)
    .await?;
    Ok(())
}

/// The levels at or below their own low-stock threshold: a level has one
/// when `min_stock` is set and `quantity <= min_stock`. Scoped to the
/// caller's reach and, when given, to one location.
pub async fn list_low_stock(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    reach: &Reach,
    location_id: Option<LocationId>,
    page: PageRequest,
) -> Result<(Vec<LevelView>, u64), sqlx::Error> {
    let reached = reach.ids();
    let rows = sqlx::query_as!(
        ViewRow,
        "SELECT s.tenant_id, s.item_id, s.location_id, s.quantity, s.min_stock,
                s.target_quantity, s.updated_at, i.name AS item_name, l.name AS location_name
         FROM stock_levels s
         JOIN items i ON i.tenant_id = s.tenant_id AND i.id = s.item_id
         JOIN locations l ON l.tenant_id = s.tenant_id AND l.id = s.location_id
         WHERE s.tenant_id = $1 AND s.min_stock IS NOT NULL AND s.quantity <= s.min_stock
           AND l.deleted_at IS NULL AND i.deleted_at IS NULL
           AND ($2::uuid[] IS NULL OR s.location_id = ANY($2))
           AND ($3::uuid IS NULL OR s.location_id = $3)
         ORDER BY lower(l.name), l.id, lower(i.name), s.item_id
         LIMIT $4 OFFSET $5",
        tenant.0,
        reached.as_deref(),
        location_id.map(|id| id.0),
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
         FROM stock_levels s
         JOIN items i ON i.tenant_id = s.tenant_id AND i.id = s.item_id
         JOIN locations l ON l.tenant_id = s.tenant_id AND l.id = s.location_id
         WHERE s.tenant_id = $1 AND s.min_stock IS NOT NULL AND s.quantity <= s.min_stock
           AND l.deleted_at IS NULL AND i.deleted_at IS NULL
           AND ($2::uuid[] IS NULL OR s.location_id = ANY($2))
           AND ($3::uuid IS NULL OR s.location_id = $3)"#,
        tenant.0,
        reached.as_deref(),
        location_id.map(|id| id.0),
    )
    .fetch_one(db)
    .await?;
    Ok((
        rows.into_iter().map(LevelView::from).collect(),
        total.try_into().unwrap_or(0),
    ))
}
