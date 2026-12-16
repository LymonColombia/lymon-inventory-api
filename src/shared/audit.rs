//! One `audit_log` row per change to the catalog, locations, targets or counts,
//! written in the same transaction as the change.

use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{auth::Principal, text_enum::text_enum};

text_enum!(AuditEntity {
    Item => "ITEM",
    Category => "CATEGORY",
    Supplier => "SUPPLIER",
    Location => "LOCATION",
    StockTemplate => "STOCK_TEMPLATE",
    StockLevel => "STOCK_LEVEL",
    StockCount => "STOCK_COUNT",
});

#[derive(Debug, Clone)]
pub struct AuditEntry {
    /// What happened, e.g. `CATEGORY_CREATED`.
    pub action: &'static str,
    pub entity: AuditEntity,
    pub entity_id: Uuid,
    /// The changed fields before the change; `None` on create.
    pub before: Option<Value>,
    /// The changed fields after the change; `None` on delete.
    pub after: Option<Value>,
}

/// Writes the row on `conn`, which should be the transaction making the change.
pub async fn record(
    conn: &mut PgConnection,
    principal: &Principal,
    entry: AuditEntry,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO audit_log
             (id, tenant_id, actor_id, actor_email, action, entity_type, entity_id,
              before_value, after_value)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        Uuid::now_v7(),
        principal.tenant_id.0,
        principal.actor.id,
        principal.actor.email,
        entry.action,
        entry.entity.as_str(),
        entry.entity_id,
        entry.before,
        entry.after,
    )
    .execute(conn)
    .await?;
    Ok(())
}
