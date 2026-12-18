//! SQL for `stock_levels`: how much of each item is in each location.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::PgExecutor;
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
