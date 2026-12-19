//! Item writes: one transaction each, with its audit row.

use rust_decimal::Decimal;
use sqlx::{PgConnection, PgPool};

use crate::{
    catalog::{
        models::{
            item::{Item, ItemInput},
            item_dto::UpdateItemRequest,
        },
        repos::{category as categories, item as repo, supplier as suppliers},
    },
    shared::{
        audit::{self, AuditEntity, AuditEntry},
        auth::Principal,
        error::AppError,
        ids::{CategoryId, ItemId, SupplierId, TenantId},
    },
};

pub fn not_found() -> AppError {
    AppError::not_found("ITEM_NOT_FOUND", "Item not found")
}

/// The item's own fields for the audit log: ids, not the names they point to.
fn snapshot(item: &Item) -> serde_json::Value {
    serde_json::json!({
        "sku": item.sku,
        "barcode": item.barcode,
        "name": item.name,
        "description": item.description,
        "categoryId": item.category_id,
        "supplierId": item.supplier_id,
        "kind": item.kind,
        "isSellable": item.is_sellable,
        "salePrice": item.sale_price,
        "unit": item.unit,
        "minStock": item.min_stock,
        "imageKey": item.image_key,
        "isActive": item.is_active,
    })
}

/// A category or supplier the item starts using must belong to the tenant and
/// not be deleted. It stays share-locked until the transaction ends, so it
/// cannot be deleted meanwhile. Pass `None` for a reference the item already
/// had: locking it again could deadlock with that row's delete, which locks
/// the row before it touches the items.
async fn check_references(
    conn: &mut PgConnection,
    tenant: TenantId,
    category: Option<CategoryId>,
    supplier: Option<SupplierId>,
) -> Result<(), AppError> {
    if let Some(category) = category
        && !categories::lock_active(&mut *conn, tenant, category).await?
    {
        return Err(AppError::not_found(
            "CATEGORY_NOT_FOUND",
            "Category not found",
        ));
    }
    if let Some(supplier) = supplier
        && !suppliers::lock_active(&mut *conn, tenant, supplier).await?
    {
        return Err(AppError::not_found(
            "SUPPLIER_NOT_FOUND",
            "Supplier not found",
        ));
    }
    Ok(())
}

pub async fn create(
    pool: &PgPool,
    principal: &Principal,
    input: ItemInput,
) -> Result<Item, AppError> {
    let item = Item::create(principal.tenant_id, input)?;
    let mut tx = pool.begin().await?;
    check_references(
        &mut tx,
        item.tenant_id,
        Some(item.category_id),
        item.supplier_id,
    )
    .await?;
    repo::insert(&mut *tx, &item).await?;
    audit::record(
        &mut tx,
        principal,
        AuditEntry {
            action: "ITEM_CREATED",
            entity: AuditEntity::Item,
            entity_id: item.id.0,
            before: None,
            after: Some(snapshot(&item)),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(item)
}

pub async fn update(
    pool: &PgPool,
    principal: &Principal,
    id: ItemId,
    request: UpdateItemRequest,
) -> Result<Item, AppError> {
    let mut tx = pool.begin().await?;
    let mut item = repo::find_for_update(&mut *tx, principal.tenant_id, id)
        .await?
        .ok_or_else(not_found)?;
    let before = snapshot(&item);
    let (old_category, old_supplier) = (item.category_id, item.supplier_id);
    let is_active = request.is_active;
    item.update(request.merge(&item))?;
    if let Some(is_active) = is_active {
        item.is_active = is_active;
    }
    check_references(
        &mut tx,
        item.tenant_id,
        (item.category_id != old_category).then_some(item.category_id),
        item.supplier_id
            .filter(|&supplier| Some(supplier) != old_supplier),
    )
    .await?;
    repo::update(&mut *tx, &item).await?;
    if let Some((before, after)) = audit::changes(&before, &snapshot(&item)) {
        audit::record(
            &mut tx,
            principal,
            AuditEntry {
                action: "ITEM_UPDATED",
                entity: AuditEntity::Item,
                entity_id: item.id.0,
                before: Some(before),
                after: Some(after),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(item)
}

/// Soft delete, only once the item has no stock anywhere. Otherwise it can be
/// deactivated (`isActive: false`), which keeps its history.
pub async fn delete(pool: &PgPool, principal: &Principal, id: ItemId) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    let item = repo::find_for_update(&mut *tx, principal.tenant_id, id)
        .await?
        .ok_or_else(not_found)?;
    if repo::total_stock(&mut *tx, principal.tenant_id, id).await? > Decimal::ZERO {
        return Err(AppError::conflict(
            "ITEM_HAS_STOCK",
            "The item still has stock; move it out first, or deactivate the item instead",
        ));
    }
    repo::soft_delete(&mut *tx, principal.tenant_id, id).await?;
    audit::record(
        &mut tx,
        principal,
        AuditEntry {
            action: "ITEM_DELETED",
            entity: AuditEntity::Item,
            entity_id: id.0,
            before: Some(snapshot(&item)),
            after: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
