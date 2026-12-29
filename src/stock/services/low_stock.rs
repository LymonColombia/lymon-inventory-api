use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde_json::json;
use sqlx::{PgConnection, PgPool};

use crate::{
    catalog::models::item::low_stock_threshold,
    locations::{repos::location as location_repo, services::location},
    outbox::{models::event::OutboxEvent, repos::event as outbox_event},
    shared::{
        auth::{Permission, Principal},
        error::AppError,
        ids::{ItemId, LocationId, TenantId},
        pagination::PageRequest,
        scope::location_not_found,
    },
    stock::{
        models::operation::Operation,
        repos::level::{self, LevelView},
    },
};

/// The low-stock levels, scoped like the other stock reads: the
/// caller's reach, and one location when `location_id` is given. A
/// location outside the reach, or missing or deleted, answers 404.
pub async fn list(
    pool: &PgPool,
    principal: &Principal,
    location_id: Option<LocationId>,
    page: PageRequest,
) -> Result<(Vec<LevelView>, u64), AppError> {
    let reach = location::reach(pool, principal, Permission::View).await?;
    if let Some(id) = location_id {
        reach.check(id)?;
        location_repo::find(pool, principal.tenant_id, id)
            .await?
            .ok_or_else(location_not_found)?;
    }
    level::list_low_stock(pool, principal.tenant_id, &reach, location_id, page)
        .await
        .map_err(AppError::from)
}

/// Records the `LOW_STOCK_CROSSED` events for the threshold crossings
/// this operation caused, in the caller's transaction. An event is only
/// recorded when the operation moved a quantity from above a threshold
/// to at or below it.
pub async fn record_crossings(
    db: &mut PgConnection,
    tenant: TenantId,
    operation: &Operation,
) -> Result<(), sqlx::Error> {
    let mut pair_deltas: BTreeMap<(ItemId, LocationId), Decimal> = BTreeMap::new();
    let mut item_deltas: BTreeMap<ItemId, Decimal> = BTreeMap::new();
    let mut pairs: BTreeSet<(ItemId, LocationId)> = BTreeSet::new();
    let mut items: BTreeSet<ItemId> = BTreeSet::new();
    for line in &operation.lines {
        if let Some(from) = line.from_location_id {
            *pair_deltas
                .entry((line.item_id, from))
                .or_insert(Decimal::ZERO) -= line.quantity;
            *item_deltas.entry(line.item_id).or_insert(Decimal::ZERO) -= line.quantity;
            pairs.insert((line.item_id, from));
            items.insert(line.item_id);
        }
        if let Some(to) = line.to_location_id {
            *pair_deltas
                .entry((line.item_id, to))
                .or_insert(Decimal::ZERO) += line.quantity;
            *item_deltas.entry(line.item_id).or_insert(Decimal::ZERO) += line.quantity;
            pairs.insert((line.item_id, to));
            items.insert(line.item_id);
        }
    }

    let mut events: Vec<OutboxEvent> = Vec::new();
    for (item_id, location_id) in pairs {
        let delta = pair_deltas
            .get(&(item_id, location_id))
            .copied()
            .unwrap_or(Decimal::ZERO);
        let (after, min_stock) = level_at(db, tenant, item_id, location_id).await?;
        let before = after - delta;
        if let Some(min_stock) = min_stock
            && before > min_stock
            && after <= min_stock
        {
            events.push(OutboxEvent::new(
                tenant,
                "LOW_STOCK_CROSSED",
                json!({
                    "threshold": "LOCATION",
                    "itemId": item_id.0,
                    "locationId": location_id.0,
                    "quantity": after.to_string(),
                    "minStock": min_stock.to_string(),
                }),
            ));
        }
    }
    for item_id in items {
        let total_after = item_total(db, tenant, item_id).await?;
        let delta = item_deltas.get(&item_id).copied().unwrap_or(Decimal::ZERO);
        let total_before = total_after - delta;
        let min_stock = item_min_stock(db, tenant, item_id)
            .await?
            .and_then(low_stock_threshold);
        if let Some(min_stock) = min_stock
            && total_before > min_stock
            && total_after <= min_stock
        {
            events.push(OutboxEvent::new(
                tenant,
                "LOW_STOCK_CROSSED",
                json!({
                    "threshold": "ITEM_TOTAL",
                    "itemId": item_id.0,
                    "quantity": total_after.to_string(),
                    "minStock": min_stock.to_string(),
                }),
            ));
        }
    }

    for event in events {
        outbox_event::insert(db, &event).await?;
    }
    Ok(())
}

async fn level_at(
    db: &mut PgConnection,
    tenant: TenantId,
    item_id: ItemId,
    location_id: LocationId,
) -> Result<(Decimal, Option<Decimal>), sqlx::Error> {
    let row = sqlx::query_as!(
        PairRow,
        "SELECT quantity, min_stock
         FROM stock_levels
         WHERE tenant_id = $1 AND item_id = $2 AND location_id = $3",
        tenant.0,
        item_id.0,
        location_id.0,
    )
    .fetch_optional(&mut *db)
    .await?;
    Ok(match row {
        Some(row) => (row.quantity, row.min_stock),
        None => (Decimal::ZERO, None),
    })
}

async fn item_total(
    db: &mut PgConnection,
    tenant: TenantId,
    item_id: ItemId,
) -> Result<Decimal, sqlx::Error> {
    let total = sqlx::query_scalar!(
        r#"SELECT COALESCE(SUM(s.quantity), 0) AS "total!"
         FROM stock_levels s
         JOIN locations l ON l.tenant_id = s.tenant_id AND l.id = s.location_id
         WHERE s.tenant_id = $1 AND s.item_id = $2 AND l.deleted_at IS NULL"#,
        tenant.0,
        item_id.0,
    )
    .fetch_one(&mut *db)
    .await?;
    Ok(total)
}

async fn item_min_stock(
    db: &mut PgConnection,
    tenant: TenantId,
    item_id: ItemId,
) -> Result<Option<Decimal>, sqlx::Error> {
    let min_stock = sqlx::query_scalar!(
        "SELECT min_stock FROM items WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL",
        tenant.0,
        item_id.0,
    )
    .fetch_optional(&mut *db)
    .await?;
    Ok(min_stock)
}

struct PairRow {
    quantity: Decimal,
    min_stock: Option<Decimal>,
}
