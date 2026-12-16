//! Category writes: one transaction each, with its audit row.

use sqlx::PgPool;

use crate::{
    catalog::{
        models::{
            category::{Category, CategoryInput},
            category_dto::{CategoryResponse, UpdateCategoryRequest},
        },
        repos::category as repo,
    },
    shared::{
        audit::{self, AuditEntity, AuditEntry},
        auth::Principal,
        error::AppError,
        ids::CategoryId,
    },
};

fn not_found() -> AppError {
    AppError::not_found("CATEGORY_NOT_FOUND", "Category not found")
}

fn snapshot(category: &Category) -> serde_json::Value {
    audit::snapshot(&CategoryResponse::from(category.clone()))
}

pub async fn create(
    pool: &PgPool,
    principal: &Principal,
    input: CategoryInput,
) -> Result<Category, AppError> {
    let category = Category::create(principal.tenant_id, input)?;
    let mut tx = pool.begin().await?;
    repo::insert(&mut *tx, &category).await?;
    audit::record(
        &mut tx,
        principal,
        AuditEntry {
            action: "CATEGORY_CREATED",
            entity: AuditEntity::Category,
            entity_id: category.id.0,
            before: None,
            after: Some(snapshot(&category)),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(category)
}

pub async fn update(
    pool: &PgPool,
    principal: &Principal,
    id: CategoryId,
    request: UpdateCategoryRequest,
) -> Result<Category, AppError> {
    let mut tx = pool.begin().await?;
    let mut category = repo::find_for_update(&mut *tx, principal.tenant_id, id)
        .await?
        .ok_or_else(not_found)?;
    let before = snapshot(&category);
    category.update(request.merge(&category))?;
    repo::update(&mut *tx, &category).await?;
    if let Some((before, after)) = audit::changes(&before, &snapshot(&category)) {
        audit::record(
            &mut tx,
            principal,
            AuditEntry {
                action: "CATEGORY_UPDATED",
                entity: AuditEntity::Category,
                entity_id: category.id.0,
                before: Some(before),
                after: Some(after),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(category)
}

/// Soft delete. Refused while an item still uses the category.
pub async fn delete(pool: &PgPool, principal: &Principal, id: CategoryId) -> Result<(), AppError> {
    let mut tx = pool.begin().await?;
    let category = repo::find_for_update(&mut *tx, principal.tenant_id, id)
        .await?
        .ok_or_else(not_found)?;
    if repo::has_items(&mut *tx, principal.tenant_id, id).await? {
        return Err(AppError::conflict(
            "CATEGORY_HAS_ITEMS",
            "Items still use this category; move them to another one first",
        ));
    }
    repo::soft_delete(&mut *tx, principal.tenant_id, id).await?;
    audit::record(
        &mut tx,
        principal,
        AuditEntry {
            action: "CATEGORY_DELETED",
            entity: AuditEntity::Category,
            entity_id: id.0,
            before: Some(snapshot(&category)),
            after: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(())
}
