//! SQL for `items`. Deleted rows (`deleted_at` set) are invisible here.
//!
//! Reads return an [`ItemView`]: the item with its category and supplier names
//! and its stock total, everything `ItemResponse` shows.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::PgExecutor;
use uuid::Uuid;

use crate::{
    catalog::models::item::{Item, ItemKind},
    shared::{
        ids::{CategoryId, ItemId, SupplierId, TenantId},
        pagination::PageRequest,
    },
};

/// An item as the API shows it.
#[derive(Debug, Clone)]
pub struct ItemView {
    pub item: Item,
    pub category_name: String,
    pub supplier_name: Option<String>,
    /// Sum of the item's stock in every location of the tenant.
    pub total_stock: Decimal,
}

/// Filters for [`list`]; `None` means "any".
#[derive(Debug, Default, Clone)]
pub struct ItemFilter<'a> {
    /// Matches anywhere in the name, SKU or barcode, ignoring case.
    pub q: Option<&'a str>,
    pub category_id: Option<CategoryId>,
    pub supplier_id: Option<SupplierId>,
    pub kind: Option<ItemKind>,
    pub sellable: Option<bool>,
    pub active: Option<bool>,
    /// Items whose total is at or below their threshold (and have one).
    pub low_stock: Option<bool>,
}

struct Row {
    id: Uuid,
    tenant_id: Uuid,
    sku: String,
    barcode: Option<String>,
    name: String,
    description: Option<String>,
    category_id: Uuid,
    supplier_id: Option<Uuid>,
    kind: String,
    is_sellable: bool,
    sale_price: Option<Decimal>,
    unit: String,
    min_stock: Decimal,
    image_key: Option<String>,
    is_active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl Row {
    fn into_item(self) -> Result<Item, sqlx::Error> {
        Ok(Item {
            id: ItemId(self.id),
            tenant_id: TenantId(self.tenant_id),
            sku: self.sku,
            barcode: self.barcode,
            name: self.name,
            description: self.description,
            category_id: CategoryId(self.category_id),
            supplier_id: self.supplier_id.map(SupplierId),
            kind: ItemKind::parse(&self.kind).map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
            is_sellable: self.is_sellable,
            sale_price: self.sale_price,
            unit: self.unit,
            min_stock: self.min_stock,
            image_key: self.image_key,
            is_active: self.is_active,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

struct ViewRow {
    id: Uuid,
    tenant_id: Uuid,
    sku: String,
    barcode: Option<String>,
    name: String,
    description: Option<String>,
    category_id: Uuid,
    supplier_id: Option<Uuid>,
    kind: String,
    is_sellable: bool,
    sale_price: Option<Decimal>,
    unit: String,
    min_stock: Decimal,
    image_key: Option<String>,
    is_active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    category_name: String,
    supplier_name: Option<String>,
    total_stock: Decimal,
}

impl ViewRow {
    fn into_view(self) -> Result<ItemView, sqlx::Error> {
        let row = Row {
            id: self.id,
            tenant_id: self.tenant_id,
            sku: self.sku,
            barcode: self.barcode,
            name: self.name,
            description: self.description,
            category_id: self.category_id,
            supplier_id: self.supplier_id,
            kind: self.kind,
            is_sellable: self.is_sellable,
            sale_price: self.sale_price,
            unit: self.unit,
            min_stock: self.min_stock,
            image_key: self.image_key,
            is_active: self.is_active,
            created_at: self.created_at,
            updated_at: self.updated_at,
        };
        Ok(ItemView {
            item: row.into_item()?,
            category_name: self.category_name,
            supplier_name: self.supplier_name,
            total_stock: self.total_stock,
        })
    }
}

pub async fn insert(db: impl PgExecutor<'_>, item: &Item) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO items (id, tenant_id, sku, barcode, name, description, category_id,
                            supplier_id, kind, is_sellable, sale_price, unit, min_stock,
                            image_key, is_active, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
        item.id.0,
        item.tenant_id.0,
        item.sku,
        item.barcode,
        item.name,
        item.description,
        item.category_id.0,
        item.supplier_id.map(|id| id.0),
        item.kind.as_str(),
        item.is_sellable,
        item.sale_price,
        item.unit,
        item.min_stock,
        item.image_key,
        item.is_active,
        item.created_at,
        item.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn update(db: impl PgExecutor<'_>, item: &Item) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE items
         SET sku = $3, barcode = $4, name = $5, description = $6, category_id = $7,
             supplier_id = $8, kind = $9, is_sellable = $10, sale_price = $11, unit = $12,
             min_stock = $13, image_key = $14, is_active = $15, updated_at = $16
         WHERE tenant_id = $1 AND id = $2",
        item.tenant_id.0,
        item.id.0,
        item.sku,
        item.barcode,
        item.name,
        item.description,
        item.category_id.0,
        item.supplier_id.map(|id| id.0),
        item.kind.as_str(),
        item.is_sellable,
        item.sale_price,
        item.unit,
        item.min_stock,
        item.image_key,
        item.is_active,
        item.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn soft_delete(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: ItemId,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE items SET deleted_at = now() WHERE tenant_id = $1 AND id = $2",
        tenant.0,
        id.0,
    )
    .execute(db)
    .await?;
    Ok(())
}

/// The item, unlocked. An operation reads it to apply the line rules.
pub async fn find(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: ItemId,
) -> Result<Option<Item>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, sku, barcode, name, description, category_id, supplier_id, kind,
                is_sellable, sale_price, unit, min_stock, image_key, is_active, created_at,
                updated_at
         FROM items
         WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?
    .map(Row::into_item)
    .transpose()
}

/// The item, locked until the transaction ends.
pub async fn find_for_update(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: ItemId,
) -> Result<Option<Item>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, sku, barcode, name, description, category_id, supplier_id, kind,
                is_sellable, sale_price, unit, min_stock, image_key, is_active, created_at,
                updated_at
         FROM items
         WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL
         FOR UPDATE",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?
    .map(Row::into_item)
    .transpose()
}

/// Stock of the item across every location of the tenant.
pub async fn total_stock(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: ItemId,
) -> Result<Decimal, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT COALESCE(sum(quantity), 0) AS "total!"
         FROM stock_levels WHERE tenant_id = $1 AND item_id = $2"#,
        tenant.0,
        id.0,
    )
    .fetch_one(db)
    .await
}

pub async fn find_view(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: ItemId,
) -> Result<Option<ItemView>, sqlx::Error> {
    sqlx::query_as!(
        ViewRow,
        r#"SELECT i.id, i.tenant_id, i.sku, i.barcode, i.name, i.description, i.category_id,
                  i.supplier_id, i.kind, i.is_sellable, i.sale_price, i.unit, i.min_stock,
                  i.image_key, i.is_active, i.created_at, i.updated_at,
                  c.name AS category_name, s.name AS "supplier_name?",
                  st.total AS "total_stock!"
           FROM items i
           JOIN categories c ON c.tenant_id = i.tenant_id AND c.id = i.category_id
           LEFT JOIN suppliers s ON s.tenant_id = i.tenant_id AND s.id = i.supplier_id
           CROSS JOIN LATERAL (
               SELECT COALESCE(sum(quantity), 0) AS total
               FROM stock_levels sl WHERE sl.tenant_id = i.tenant_id AND sl.item_id = i.id
           ) st
           WHERE i.tenant_id = $1 AND i.id = $2 AND i.deleted_at IS NULL"#,
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?
    .map(ViewRow::into_view)
    .transpose()
}

/// One page of the tenant's items by name, and how many match in all.
pub async fn list(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    filter: &ItemFilter<'_>,
    page: PageRequest,
) -> Result<(Vec<ItemView>, u64), sqlx::Error> {
    let kind = filter.kind.map(ItemKind::as_str);
    let category = filter.category_id.map(|id| id.0);
    let supplier = filter.supplier_id.map(|id| id.0);
    let rows = sqlx::query_as!(
        ViewRow,
        r#"SELECT i.id, i.tenant_id, i.sku, i.barcode, i.name, i.description, i.category_id,
                  i.supplier_id, i.kind, i.is_sellable, i.sale_price, i.unit, i.min_stock,
                  i.image_key, i.is_active, i.created_at, i.updated_at,
                  c.name AS category_name, s.name AS "supplier_name?",
                  st.total AS "total_stock!"
           FROM items i
           JOIN categories c ON c.tenant_id = i.tenant_id AND c.id = i.category_id
           LEFT JOIN suppliers s ON s.tenant_id = i.tenant_id AND s.id = i.supplier_id
           CROSS JOIN LATERAL (
               SELECT COALESCE(sum(quantity), 0) AS total
               FROM stock_levels sl WHERE sl.tenant_id = i.tenant_id AND sl.item_id = i.id
           ) st
           WHERE i.tenant_id = $1 AND i.deleted_at IS NULL
             AND ($2::text IS NULL
                  OR strpos(lower(i.name), lower($2)) > 0
                  OR strpos(lower(i.sku), lower($2)) > 0
                  OR strpos(lower(coalesce(i.barcode, '')), lower($2)) > 0)
             AND ($3::uuid IS NULL OR i.category_id = $3)
             AND ($4::uuid IS NULL OR i.supplier_id = $4)
             AND ($5::text IS NULL OR i.kind = $5)
             AND ($6::bool IS NULL OR i.is_sellable = $6)
             AND ($7::bool IS NULL OR i.is_active = $7)
             AND ($8::bool IS NULL OR (i.min_stock > 0 AND st.total <= i.min_stock) = $8)
           ORDER BY lower(i.name), i.id
           LIMIT $9 OFFSET $10"#,
        tenant.0,
        filter.q,
        category,
        supplier,
        kind,
        filter.sellable,
        filter.active,
        filter.low_stock,
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
           FROM items i
           CROSS JOIN LATERAL (
               SELECT COALESCE(sum(quantity), 0) AS total
               FROM stock_levels sl WHERE sl.tenant_id = i.tenant_id AND sl.item_id = i.id
           ) st
           WHERE i.tenant_id = $1 AND i.deleted_at IS NULL
             AND ($2::text IS NULL
                  OR strpos(lower(i.name), lower($2)) > 0
                  OR strpos(lower(i.sku), lower($2)) > 0
                  OR strpos(lower(coalesce(i.barcode, '')), lower($2)) > 0)
             AND ($3::uuid IS NULL OR i.category_id = $3)
             AND ($4::uuid IS NULL OR i.supplier_id = $4)
             AND ($5::text IS NULL OR i.kind = $5)
             AND ($6::bool IS NULL OR i.is_sellable = $6)
             AND ($7::bool IS NULL OR i.is_active = $7)
             AND ($8::bool IS NULL OR (i.min_stock > 0 AND st.total <= i.min_stock) = $8)"#,
        tenant.0,
        filter.q,
        category,
        supplier,
        kind,
        filter.sellable,
        filter.active,
        filter.low_stock,
    )
    .fetch_one(db)
    .await?;
    let items = rows
        .into_iter()
        .map(ViewRow::into_view)
        .collect::<Result<_, _>>()?;
    Ok((items, total.try_into().unwrap_or(0)))
}
