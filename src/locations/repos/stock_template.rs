//! SQL for `stock_templates` and their items.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::{
    locations::models::stock_template::{StockTemplate, StockTemplateItem},
    shared::{
        ids::{ItemId, StockTemplateId, TenantId},
        pagination::PageRequest,
    },
};

/// A template row, without its items.
pub struct StockTemplateRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<StockTemplateRow> for StockTemplate {
    fn from(row: StockTemplateRow) -> Self {
        Self {
            id: StockTemplateId(row.id),
            tenant_id: TenantId(row.tenant_id),
            name: row.name,
            description: row.description,
            items: Vec::new(),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

/// One page of the templates, by name.
pub async fn list(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    page: PageRequest,
) -> Result<(Vec<StockTemplate>, u64), sqlx::Error> {
    let rows = sqlx::query_as!(
        StockTemplateRow,
        "SELECT id, tenant_id, name, description, created_at, updated_at
         FROM stock_templates
         WHERE tenant_id = $1
         ORDER BY lower(name), id
         LIMIT $2 OFFSET $3",
        tenant.0,
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!"
         FROM stock_templates WHERE tenant_id = $1"#,
        tenant.0,
    )
    .fetch_one(db)
    .await?;
    let mut templates: Vec<StockTemplate> = rows.into_iter().map(StockTemplate::from).collect();
    let ids: Vec<StockTemplateId> = templates.iter().map(|template| template.id).collect();
    let items = find_items(db, tenant, &ids).await?;
    let mut by_template: HashMap<StockTemplateId, Vec<StockTemplateItem>> = HashMap::new();
    for (template_id, item) in items {
        by_template.entry(template_id).or_default().push(item);
    }
    for template in &mut templates {
        template.items = by_template.remove(&template.id).unwrap_or_default();
    }
    Ok((templates, total.try_into().unwrap_or(0)))
}

/// The template with this id, with its items.
pub async fn find(
    db: &mut PgConnection,
    tenant: TenantId,
    id: StockTemplateId,
) -> Result<Option<StockTemplate>, sqlx::Error> {
    let row = sqlx::query_as!(
        StockTemplateRow,
        "SELECT id, tenant_id, name, description, created_at, updated_at
         FROM stock_templates
         WHERE tenant_id = $1 AND id = $2",
        tenant.0,
        id.0,
    )
    .fetch_optional(&mut *db)
    .await?;
    match row {
        Some(row) => {
            let mut template = StockTemplate::from(row);
            let items = find_items(&mut *db, tenant, std::slice::from_ref(&id)).await?;
            template.items = items.into_iter().map(|(_, item)| item).collect();
            Ok(Some(template))
        }
        None => Ok(None),
    }
}

pub async fn insert(
    db: &mut PgConnection,
    tenant: TenantId,
    template: &StockTemplate,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO stock_templates (id, tenant_id, name, description, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6)",
        template.id.0,
        tenant.0,
        template.name,
        template.description,
        template.created_at,
        template.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn insert_items(
    db: &mut PgConnection,
    tenant: TenantId,
    template_id: StockTemplateId,
    items: &[StockTemplateItem],
) -> Result<(), sqlx::Error> {
    for item in items {
        sqlx::query!(
            "INSERT INTO stock_template_items (tenant_id, template_id, item_id, target_quantity)
             VALUES ($1, $2, $3, $4)",
            tenant.0,
            template_id.0,
            item.item_id.0,
            item.target_quantity,
        )
        .execute(&mut *db)
        .await?;
    }
    Ok(())
}

/// The items of the given templates, one `(template, item)` per row.
pub async fn find_items(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    template_ids: &[StockTemplateId],
) -> Result<Vec<(StockTemplateId, StockTemplateItem)>, sqlx::Error> {
    if template_ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = sqlx::query_as!(
        TemplateItemRow,
        "SELECT template_id, item_id, target_quantity
         FROM stock_template_items
         WHERE tenant_id = $1 AND template_id = ANY($2)
         ORDER BY template_id, item_id",
        tenant.0,
        &template_ids.iter().map(|id| id.0).collect::<Vec<_>>(),
    )
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            (
                StockTemplateId(row.template_id),
                StockTemplateItem {
                    item_id: ItemId(row.item_id),
                    target_quantity: row.target_quantity,
                },
            )
        })
        .collect())
}

struct TemplateItemRow {
    template_id: Uuid,
    item_id: Uuid,
    target_quantity: Decimal,
}
