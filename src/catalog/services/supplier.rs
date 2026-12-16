//! Supplier writes: one transaction each, with its audit rows.

use serde_json::json;
use sqlx::PgPool;

use crate::{
    catalog::{
        models::{
            supplier::{Supplier, SupplierInput},
            supplier_dto::{SupplierResponse, UpdateSupplierRequest},
        },
        repos::supplier as repo,
    },
    shared::{
        audit::{self, AuditEntity, AuditEntry},
        auth::Principal,
        error::AppError,
        ids::SupplierId,
    },
};

pub fn not_found() -> AppError {
    AppError::not_found("SUPPLIER_NOT_FOUND", "Supplier not found")
}

fn snapshot(supplier: &Supplier) -> serde_json::Value {
    audit::snapshot(&SupplierResponse::from(supplier.clone()))
}

pub async fn create(
    pool: &PgPool,
    principal: &Principal,
    input: SupplierInput,
) -> Result<Supplier, AppError> {
    let supplier = Supplier::create(principal.tenant_id, input)?;
    let mut tx = pool.begin().await?;
    repo::insert(&mut *tx, &supplier).await?;
    audit::record(
        &mut tx,
        principal,
        AuditEntry {
            action: "SUPPLIER_CREATED",
            entity: AuditEntity::Supplier,
            entity_id: supplier.id.0,
            before: None,
            after: Some(snapshot(&supplier)),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(supplier)
}

pub async fn update(
    pool: &PgPool,
    principal: &Principal,
    id: SupplierId,
    request: UpdateSupplierRequest,
) -> Result<Supplier, AppError> {
    let mut tx = pool.begin().await?;
    let mut supplier = repo::find_for_update(&mut *tx, principal.tenant_id, id)
        .await?
        .ok_or_else(not_found)?;
    let before = snapshot(&supplier);
    supplier.update(request.merge(&supplier))?;
    repo::update(&mut *tx, &supplier).await?;
    if let Some((before, after)) = audit::changes(&before, &snapshot(&supplier)) {
        audit::record(
            &mut tx,
            principal,
            AuditEntry {
                action: "SUPPLIER_UPDATED",
                entity: AuditEntity::Supplier,
                entity_id: supplier.id.0,
                before: Some(before),
                after: Some(after),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(supplier)
}

/// Soft delete. While items still have the supplier it is refused, unless
/// `unassign_items`, which clears the supplier from them first (one audit row
/// per item).
pub async fn delete(
    pool: &PgPool,
    principal: &Principal,
    id: SupplierId,
    unassign_items: bool,
) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    let supplier = repo::find_for_update(&mut *tx, principal.tenant_id, id)
        .await?
        .ok_or_else(not_found)?;
    if unassign_items {
        for item in repo::unassign_items(&mut *tx, principal.tenant_id, id).await? {
            audit::record(
                &mut tx,
                principal,
                AuditEntry {
                    action: "ITEM_UPDATED",
                    entity: AuditEntity::Item,
                    entity_id: item,
                    before: Some(json!({ "supplierId": id })),
                    after: Some(json!({ "supplierId": null })),
                },
            )
            .await?;
        }
    } else if repo::has_items(&mut *tx, principal.tenant_id, id).await? {
        return Err(AppError::conflict(
            "SUPPLIER_HAS_ITEMS",
            "Items still have this supplier; delete with unassignItems=true to clear it from them",
        ));
    }
    repo::soft_delete(&mut *tx, principal.tenant_id, id).await?;
    audit::record(
        &mut tx,
        principal,
        AuditEntry {
            action: "SUPPLIER_DELETED",
            entity: AuditEntity::Supplier,
            entity_id: id.0,
            before: Some(snapshot(&supplier)),
            after: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
