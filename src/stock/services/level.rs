//! Reads and writes of stock levels at a location: the location stock
//! view, with or without its subtree, and the target thresholds.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgPool};

use crate::{
    catalog::repos::item as item_repo,
    locations::{repos::location as location_repo, services::location},
    shared::{
        audit::{self, AuditEntity, AuditEntry},
        auth::{Permission, Principal},
        error::{AppError, DomainError},
        ids::{ItemId, LocationId},
        pagination::PageRequest,
        scope::location_not_found,
    },
    stock::{
        models::level::StockLevel,
        models::level_dto::{SetTargetsRequest, StockLevelResponse},
        repos::level::{self as repo, LevelView, ThresholdPair},
    },
};

/// The stock of one location: with its subtree when `include_descendants`.
pub async fn location_stock(
    pool: &PgPool,
    principal: &Principal,
    id: LocationId,
    include_descendants: bool,
    page: PageRequest,
) -> Result<(Vec<LevelView>, u64), AppError> {
    let reach = location::reach(pool, principal, Permission::View).await?;
    reach.check(id)?;
    let tenant = principal.tenant_id;
    location_repo::find(pool, tenant, id)
        .await?
        .ok_or_else(location_not_found)?;
    let levels = if include_descendants {
        repo::list_for_location_subtree(pool, tenant, id, page).await?
    } else {
        repo::list_for_location(pool, tenant, id, page).await?
    };
    Ok(levels)
}

/// `PUT /v1/locations/{id}/targets`: sets the target quantity and the
/// low-stock threshold of the given items. Only the thresholds move;
/// the quantity is never touched.
pub async fn set_targets(
    pool: &PgPool,
    principal: &Principal,
    id: LocationId,
    request: SetTargetsRequest,
) -> Result<Vec<LevelView>, AppError> {
    let scope = principal.require(Permission::Manage)?;
    if request.lines.is_empty() {
        return Err(AppError::Domain(DomainError::rule(
            "At least one line is required",
        )));
    }
    let mut seen = HashSet::new();
    for (index, line) in request.lines.iter().enumerate() {
        if !seen.insert(line.item_id) {
            return Err(AppError::Domain(DomainError::Line {
                line: index,
                message: "Item is repeated".into(),
            }));
        }
        let mut level = StockLevel {
            tenant_id: principal.tenant_id,
            item_id: line.item_id,
            location_id: id,
            quantity: Decimal::ZERO,
            min_stock: None,
            target_quantity: None,
            updated_at: Utc::now(),
        };
        level.set_thresholds(line.min_stock, line.target_quantity)?;
    }

    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    let location = location_repo::find_for_update(&mut *tx, tenant, id)
        .await?
        .filter(|location| reach.contains(location.id))
        .ok_or_else(location_not_found)?;

    let mut items: HashMap<ItemId, String> = HashMap::new();
    for (index, line) in request.lines.iter().enumerate() {
        if let Some(item) = item_repo::find(&mut *tx, tenant, line.item_id).await? {
            items.insert(line.item_id, item.name);
        } else {
            return Err(AppError::Domain(DomainError::Line {
                line: index,
                message: "Unknown item".into(),
            }));
        }
    }

    let desired: Vec<ThresholdPair> = request
        .lines
        .iter()
        .map(|line| (line.item_id, line.min_stock, line.target_quantity))
        .collect();
    let item_ids: Vec<uuid::Uuid> = desired.iter().map(|(item_id, _, _)| item_id.0).collect();
    let before: HashMap<ItemId, StockLevel> =
        repo::lock_levels_at_location(&mut tx, tenant, location.id, &item_ids)
            .await?
            .into_iter()
            .map(|level| (level.item_id, level))
            .collect();

    let changed: Vec<ThresholdPair> = desired
        .iter()
        .filter(
            |(item_id, min_stock, target_quantity)| match before.get(item_id) {
                None => true,
                Some(level) => {
                    level.min_stock != *min_stock || level.target_quantity != *target_quantity
                }
            },
        )
        .copied()
        .collect();
    let updated = repo::upsert_thresholds(&mut tx, tenant, location.id, &changed).await?;
    let updated: HashMap<ItemId, StockLevel> = updated
        .into_iter()
        .map(|level| (level.item_id, level))
        .collect();

    let mut views: Vec<LevelView> = desired
        .iter()
        .map(|(item_id, _, _)| {
            let level = updated
                .get(item_id)
                .or_else(|| before.get(item_id))
                .cloned()
                .expect("every requested item is new or unchanged");
            LevelView {
                level,
                item_name: items[item_id].clone(),
                location_name: location.name.clone(),
            }
        })
        .collect();
    views.sort_by(|a, b| {
        (a.item_name.to_lowercase(), a.level.item_id)
            .cmp(&(b.item_name.to_lowercase(), b.level.item_id))
    });

    for (item_id, _, _) in &changed {
        record_target_audit(
            &mut tx,
            principal,
            location.id,
            &items[item_id],
            &location.name,
            before.get(item_id),
            &updated[item_id],
        )
        .await?;
    }

    tx.commit().await?;
    Ok(views)
}

/// Writes the audit row for one changed target level, storing only the
/// fields that changed.
pub(crate) async fn record_target_audit(
    db: &mut PgConnection,
    principal: &Principal,
    location_id: LocationId,
    item_name: &str,
    location_name: &str,
    before: Option<&StockLevel>,
    after: &StockLevel,
) -> Result<(), sqlx::Error> {
    let after_snapshot = snapshot_level(after, item_name, location_name);
    let entry = match before {
        None => AuditEntry {
            action: "STOCK_LEVEL_TARGETS_SET",
            entity: AuditEntity::StockLevel,
            entity_id: location_id.0,
            before: None,
            after: Some(after_snapshot),
        },
        Some(before) => {
            let before_snapshot = snapshot_level(before, item_name, location_name);
            let Some((mut was, mut now)) = audit::changes(&before_snapshot, &after_snapshot) else {
                return Ok(());
            };
            // The row's id is the location's: keep which item changed.
            for side in [&mut was, &mut now] {
                if let serde_json::Value::Object(fields) = side {
                    fields.insert("item".into(), after_snapshot["item"].clone());
                }
            }
            AuditEntry {
                action: "STOCK_LEVEL_TARGETS_SET",
                entity: AuditEntity::StockLevel,
                entity_id: location_id.0,
                before: Some(was),
                after: Some(now),
            }
        }
    };
    audit::record(db, principal, entry).await
}

/// A snapshot of one level, as its API response shows it.
fn snapshot_level(level: &StockLevel, item_name: &str, location_name: &str) -> serde_json::Value {
    audit::snapshot(&StockLevelResponse::new(
        level.clone(),
        item_name.to_string(),
        location_name.to_string(),
    ))
}
