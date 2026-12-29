use std::collections::{BTreeSet, HashMap, HashSet};

use rust_decimal::Decimal;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    catalog::{models::item::Item, repos::item as item_repo},
    counts::{
        models::{
            count::{CountLine, StockCount},
            count_dto::{
                CountAdjustmentResponse, CountResponse, ListCountsQuery, PostCountResponse,
                RecordCountLinesRequest,
            },
        },
        repos::count as repo,
    },
    locations::repos::location as location_repo,
    shared::{
        audit::{self, AuditEntity, AuditEntry},
        auth::{Permission, Principal},
        dto::NamedRef,
        error::{AppError, DomainError},
        ids::{CountId, ItemId, LocationId, TenantId},
        pagination::PageRequest,
        scope::{Reach, location_not_found},
    },
    stock::{
        models::operation::{NewOperation, Operation, OperationType},
        repos::{level as level_repo, operation as operation_repo},
        services::operation as operation_service,
    },
};

fn count_not_found() -> AppError {
    AppError::not_found("COUNT_NOT_FOUND", "Count not found")
}

fn require_scoped(count: &StockCount, reach: &Reach) -> Result<(), AppError> {
    if reach.contains(count.location_id) {
        Ok(())
    } else {
        Err(count_not_found())
    }
}

async fn lock_count(
    db: &mut PgConnection,
    tenant: TenantId,
    id: CountId,
    reach: &Reach,
) -> Result<StockCount, AppError> {
    let count = repo::find_for_update(db, tenant, id)
        .await?
        .ok_or_else(count_not_found)?;
    require_scoped(&count, reach)?;
    Ok(count)
}

fn audit_snapshot(count: &StockCount) -> Value {
    audit::snapshot(&CountResponse::from(count.clone()))
}

async fn record_audit(
    db: &mut PgConnection,
    principal: &Principal,
    action: &'static str,
    count_id: CountId,
    before: Option<Value>,
    after: Option<Value>,
) -> Result<(), AppError> {
    audit::record(
        db,
        principal,
        AuditEntry {
            action,
            entity: AuditEntity::StockCount,
            entity_id: count_id.0,
            before,
            after,
        },
    )
    .await?;
    Ok(())
}

async fn record_changes(
    db: &mut PgConnection,
    principal: &Principal,
    action: &'static str,
    before: &StockCount,
    after: &StockCount,
) -> Result<(), AppError> {
    if let Some((was, now)) = audit::changes(&audit_snapshot(before), &audit_snapshot(after)) {
        record_audit(db, principal, action, after.id, Some(was), Some(now)).await?;
    }
    Ok(())
}

pub async fn open(
    pool: &PgPool,
    principal: &Principal,
    location_id: LocationId,
) -> Result<CountResponse, AppError> {
    let scope = principal.require(Permission::Move)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    reach.check(location_id)?;
    let location = location_repo::find_for_update(&mut *tx, tenant, location_id)
        .await?
        .ok_or_else(location_not_found)?;
    let snapshot =
        level_repo::positive_quantities_at_location(&mut *tx, tenant, location.id).await?;
    let expected = snapshot
        .into_iter()
        .map(|(item_id, quantity)| (ItemId(item_id), quantity))
        .collect::<Vec<_>>();
    let count = StockCount::open(tenant, location_id, principal.actor.id, expected);
    repo::insert(&mut tx, tenant, &count).await?;
    repo::insert_lines(&mut tx, tenant, count.id, &count.lines).await?;
    record_audit(
        &mut tx,
        principal,
        "STOCK_COUNT_OPENED",
        count.id,
        None,
        Some(audit_snapshot(&count)),
    )
    .await?;
    tx.commit().await?;
    Ok(CountResponse::from(count))
}

pub async fn list(
    pool: &PgPool,
    principal: &Principal,
    query: ListCountsQuery,
    page: PageRequest,
) -> Result<(Vec<CountResponse>, u64), AppError> {
    let scope = principal.require(Permission::View)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    let filter = repo::CountFilter {
        location_id: query.location_id,
        status: query.status,
    };
    let (counts, total) = repo::list(&mut tx, tenant, reach.ids(), &filter, page).await?;
    let responses = counts.into_iter().map(CountResponse::from).collect();
    tx.commit().await?;
    Ok((responses, total))
}

pub async fn show(
    pool: &PgPool,
    principal: &Principal,
    id: CountId,
) -> Result<CountResponse, AppError> {
    let scope = principal.require(Permission::View)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    let count = repo::find(&mut tx, tenant, id)
        .await?
        .ok_or_else(count_not_found)?;
    require_scoped(&count, &reach)?;
    tx.commit().await?;
    Ok(CountResponse::from(count))
}

pub async fn record_lines(
    pool: &PgPool,
    principal: &Principal,
    id: CountId,
    request: RecordCountLinesRequest,
) -> Result<CountResponse, AppError> {
    let scope = principal.require(Permission::Move)?;
    if request.lines.is_empty() {
        return Err(AppError::Domain(DomainError::Line {
            line: 0,
            message: "At least one line is required".into(),
        }));
    }
    let mut seen = HashSet::new();
    for (index, line) in request.lines.iter().enumerate() {
        if !seen.insert(line.item_id) {
            return Err(AppError::Domain(DomainError::Line {
                line: index,
                message: "Item is repeated".into(),
            }));
        }
    }
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    let mut count = lock_count(&mut tx, tenant, id, &reach).await?;
    for (index, line) in request.lines.iter().enumerate() {
        if item_repo::find(&mut *tx, tenant, line.item_id)
            .await?
            .is_none()
        {
            return Err(AppError::Domain(DomainError::Line {
                line: index,
                message: "Unknown item".into(),
            }));
        }
    }
    let item_ids: Vec<Uuid> = request
        .lines
        .iter()
        .map(|line| line.item_id.0)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let levels =
        level_repo::lock_levels_at_location(&mut tx, tenant, count.location_id, &item_ids).await?;
    let on_hand: HashMap<ItemId, Decimal> = levels
        .into_iter()
        .map(|level| (level.item_id, level.quantity))
        .collect();
    let before = count.clone();
    for line in &request.lines {
        let current = on_hand.get(&line.item_id).copied().unwrap_or(Decimal::ZERO);
        count.record(line.item_id, line.counted_qty, current)?;
    }
    count.lines.sort_by_key(|line| line.item_id.0);
    let before_lines: HashMap<ItemId, (Decimal, Option<Decimal>)> = before
        .lines
        .iter()
        .map(|line| (line.item_id, (line.expected_qty, line.counted_qty)))
        .collect();
    let changed: Vec<CountLine> = count
        .lines
        .iter()
        .filter(|line| match before_lines.get(&line.item_id) {
            None => true,
            Some((expected, counted)) => {
                *expected != line.expected_qty || *counted != line.counted_qty
            }
        })
        .cloned()
        .collect();
    for line in &changed {
        match before_lines.get(&line.item_id) {
            None => repo::insert_line(&mut tx, tenant, count.id, line).await?,
            Some(_) => repo::update_line(&mut tx, tenant, count.id, line).await?,
        }
    }
    // `1.0` and `1.00` are equal but snapshot differently: decide by the lines.
    if !changed.is_empty() {
        record_changes(
            &mut tx,
            principal,
            "STOCK_COUNT_LINES_RECORDED",
            &before,
            &count,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(CountResponse::from(count))
}

pub async fn post(
    pool: &PgPool,
    principal: &Principal,
    id: CountId,
) -> Result<PostCountResponse, AppError> {
    let scope = principal.require(Permission::Move)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    let mut count = lock_count(&mut tx, tenant, id, &reach).await?;
    count.ensure_open()?;
    let before = count.clone();
    let adjustment_lines = count.adjustment_lines();
    let item_ids: Vec<Uuid> = adjustment_lines
        .iter()
        .map(|line| line.item_id.0)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let mut items: HashMap<ItemId, Item> = HashMap::new();
    for item_id in &item_ids {
        if let Some(item) = item_repo::find(&mut *tx, tenant, ItemId(*item_id)).await? {
            items.insert(ItemId(*item_id), item);
        }
    }
    let operation_id = if adjustment_lines.is_empty() {
        None
    } else {
        if !location_repo::lock_active(&mut *tx, tenant, count.location_id).await? {
            return Err(location_not_found());
        }
        let new = NewOperation {
            kind: OperationType::Count,
            reference: None,
            note: None,
            idempotency_key: None,
            lines: adjustment_lines,
        };
        let operation = Operation::create(tenant, principal.actor.clone(), new, &items)?;
        operation_repo::insert(&mut *tx, &operation).await?;
        let operation = operation_service::apply_operation(&mut tx, tenant, &operation).await?;
        Some(operation.id)
    };
    count.mark_posted(operation_id)?;
    repo::set_status(&mut tx, tenant, &count).await?;
    record_changes(&mut tx, principal, "STOCK_COUNT_POSTED", &before, &count).await?;
    let mut adjustments = Vec::new();
    for line in &count.lines {
        if let Some(counted) = line.counted_qty {
            let delta = counted - line.expected_qty;
            if !delta.is_zero() {
                let name = items
                    .get(&line.item_id)
                    .map(|item| item.name.clone())
                    .ok_or_else(|| AppError::Internal("Unknown item".into()))?;
                adjustments.push(CountAdjustmentResponse {
                    item: NamedRef {
                        id: line.item_id,
                        name,
                    },
                    delta,
                });
            }
        }
    }
    tx.commit().await?;
    Ok(PostCountResponse {
        operation_id: count.operation_id,
        adjustments,
    })
}

pub async fn cancel(
    pool: &PgPool,
    principal: &Principal,
    id: CountId,
) -> Result<CountResponse, AppError> {
    let scope = principal.require(Permission::Move)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    let mut count = lock_count(&mut tx, tenant, id, &reach).await?;
    let before = count.clone();
    count.cancel()?;
    repo::set_status(&mut tx, tenant, &count).await?;
    record_changes(&mut tx, principal, "STOCK_COUNT_CANCELLED", &before, &count).await?;
    tx.commit().await?;
    Ok(CountResponse::from(count))
}
