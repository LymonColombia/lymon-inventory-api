//! SQL for `categories`. Deleted rows (`deleted_at` set) are invisible here.

use chrono::{DateTime, Utc};
use sqlx::PgExecutor;
use uuid::Uuid;

use crate::{
    catalog::models::category::Category,
    shared::{
        ids::{CategoryId, TenantId},
        pagination::PageRequest,
    },
};

struct Row {
    id: Uuid,
    tenant_id: Uuid,
    name: String,
    description: Option<String>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<Row> for Category {
    fn from(row: Row) -> Self {
        Self {
            id: CategoryId(row.id),
            tenant_id: TenantId(row.tenant_id),
            name: row.name,
            description: row.description,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub async fn insert(db: impl PgExecutor<'_>, category: &Category) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO categories (id, tenant_id, name, description, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
        category.id.0,
        category.tenant_id.0,
        category.name,
        category.description,
        category.created_at,
        category.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The category, locked until the transaction ends, so two edits can't
/// overwrite each other.
pub async fn find_for_update(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: CategoryId,
) -> Result<Option<Category>, sqlx::Error> {
    let row = sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, name, description, created_at, updated_at
         FROM categories
         WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL
         FOR UPDATE",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(Category::from))
}

pub async fn update(db: impl PgExecutor<'_>, category: &Category) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE categories SET name = $3, description = $4, updated_at = $5
         WHERE tenant_id = $1 AND id = $2",
        category.tenant_id.0,
        category.id.0,
        category.name,
        category.description,
        category.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn soft_delete(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: CategoryId,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE categories SET deleted_at = now() WHERE tenant_id = $1 AND id = $2",
        tenant.0,
        id.0,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Whether any item that isn't deleted belongs to the category.
pub async fn has_items(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: CategoryId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
             SELECT 1 FROM items
             WHERE tenant_id = $1 AND category_id = $2 AND deleted_at IS NULL
         ) AS "exists!""#,
        tenant.0,
        id.0,
    )
    .fetch_one(db)
    .await
}

/// One page of the tenant's categories by name, and how many match in all.
/// `q` matches anywhere in the name, ignoring case.
pub async fn list(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    q: Option<&str>,
    page: PageRequest,
) -> Result<(Vec<Category>, u64), sqlx::Error> {
    let rows = sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, name, description, created_at, updated_at
         FROM categories
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND ($2::text IS NULL OR strpos(lower(name), lower($2)) > 0)
         ORDER BY lower(name), id
         LIMIT $3 OFFSET $4",
        tenant.0,
        q,
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM categories
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND ($2::text IS NULL OR strpos(lower(name), lower($2)) > 0)"#,
        tenant.0,
        q,
    )
    .fetch_one(db)
    .await?;
    Ok((
        rows.into_iter().map(Category::from).collect(),
        total.try_into().unwrap_or(0),
    ))
}

/// Whether the category exists (and isn't deleted), holding a share lock until
/// the transaction ends so it can't be deleted while an item starts using it.
pub async fn lock_active(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: CategoryId,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query_scalar!(
        "SELECT id FROM categories WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL FOR SHARE",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.is_some())
}
