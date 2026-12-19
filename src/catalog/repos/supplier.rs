//! SQL for `suppliers`. Deleted rows (`deleted_at` set) are invisible here.

use chrono::{DateTime, Utc};
use sqlx::PgExecutor;
use uuid::Uuid;

use crate::{
    catalog::models::supplier::Supplier,
    shared::{
        ids::{SupplierId, TenantId},
        pagination::PageRequest,
    },
};

struct Row {
    id: Uuid,
    tenant_id: Uuid,
    name: String,
    contact_email: String,
    contact_phone: String,
    country: String,
    city: String,
    nit: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<Row> for Supplier {
    fn from(row: Row) -> Self {
        Self {
            id: SupplierId(row.id),
            tenant_id: TenantId(row.tenant_id),
            name: row.name,
            contact_email: row.contact_email,
            contact_phone: row.contact_phone,
            country: row.country,
            city: row.city,
            nit: row.nit,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

pub async fn insert(db: impl PgExecutor<'_>, supplier: &Supplier) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO suppliers (id, tenant_id, name, contact_email, contact_phone, country, city,
                                nit, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        supplier.id.0,
        supplier.tenant_id.0,
        supplier.name,
        supplier.contact_email,
        supplier.contact_phone,
        supplier.country,
        supplier.city,
        supplier.nit,
        supplier.created_at,
        supplier.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn find(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: SupplierId,
) -> Result<Option<Supplier>, sqlx::Error> {
    let row = sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, name, contact_email, contact_phone, country, city, nit,
                created_at, updated_at
         FROM suppliers
         WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(Supplier::from))
}

/// The supplier, locked until the transaction ends.
pub async fn find_for_update(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: SupplierId,
) -> Result<Option<Supplier>, sqlx::Error> {
    let row = sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, name, contact_email, contact_phone, country, city, nit,
                created_at, updated_at
         FROM suppliers
         WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL
         FOR UPDATE",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.map(Supplier::from))
}

pub async fn update(db: impl PgExecutor<'_>, supplier: &Supplier) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE suppliers
         SET name = $3, contact_email = $4, contact_phone = $5, country = $6, city = $7,
             nit = $8, updated_at = $9
         WHERE tenant_id = $1 AND id = $2",
        supplier.tenant_id.0,
        supplier.id.0,
        supplier.name,
        supplier.contact_email,
        supplier.contact_phone,
        supplier.country,
        supplier.city,
        supplier.nit,
        supplier.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn soft_delete(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: SupplierId,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE suppliers SET deleted_at = now() WHERE tenant_id = $1 AND id = $2",
        tenant.0,
        id.0,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// Whether any item that isn't deleted has this supplier.
pub async fn has_items(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: SupplierId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
             SELECT 1 FROM items
             WHERE tenant_id = $1 AND supplier_id = $2 AND deleted_at IS NULL
         ) AS "exists!""#,
        tenant.0,
        id.0,
    )
    .fetch_one(db)
    .await
}

/// Clears the supplier from its items that aren't deleted, and returns their ids.
pub async fn unassign_items(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: SupplierId,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar!(
        "UPDATE items SET supplier_id = NULL, updated_at = now()
         WHERE tenant_id = $1 AND supplier_id = $2 AND deleted_at IS NULL
         RETURNING id",
        tenant.0,
        id.0,
    )
    .fetch_all(db)
    .await
}

/// One page of the tenant's suppliers by name, and how many match in all.
/// `q` matches anywhere in the name or the NIT, ignoring case.
pub async fn list(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    q: Option<&str>,
    page: PageRequest,
) -> Result<(Vec<Supplier>, u64), sqlx::Error> {
    let rows = sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, name, contact_email, contact_phone, country, city, nit,
                created_at, updated_at
         FROM suppliers
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND ($2::text IS NULL
                OR strpos(lower(name), lower($2)) > 0
                OR strpos(nit, upper($2)) > 0)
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
        r#"SELECT count(*) AS "count!" FROM suppliers
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND ($2::text IS NULL
                OR strpos(lower(name), lower($2)) > 0
                OR strpos(nit, upper($2)) > 0)"#,
        tenant.0,
        q,
    )
    .fetch_one(db)
    .await?;
    Ok((
        rows.into_iter().map(Supplier::from).collect(),
        total.try_into().unwrap_or(0),
    ))
}

/// Whether the supplier exists (and isn't deleted), holding a share lock until
/// the transaction ends so it can't be deleted while an item starts using it.
pub async fn lock_active(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: SupplierId,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query_scalar!(
        "SELECT id FROM suppliers WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL FOR SHARE",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.is_some())
}
