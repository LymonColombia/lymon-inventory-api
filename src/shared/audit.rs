//! One `audit_log` row per change to the catalog, locations, targets or counts,
//! written in the same transaction as the change.

use serde::Serialize;
use serde_json::{Map, Value};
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

/// Fields left out of an audit diff: they change on every write.
const IGNORED: [&str; 2] = ["createdAt", "updatedAt"];

/// A snapshot for `before` or `after`: the entity as its API response shows it.
pub fn snapshot(entity: &impl Serialize) -> Value {
    let mut value = serde_json::to_value(entity).unwrap_or(Value::Null);
    if let Value::Object(fields) = &mut value {
        for name in IGNORED {
            fields.remove(name);
        }
    }
    value
}

/// The fields that differ between two snapshots, as `(before, after)` with
/// only those fields, or `None` when nothing changed.
pub fn changes(before: &Value, after: &Value) -> Option<(Value, Value)> {
    let (Value::Object(old), Value::Object(new)) = (before, after) else {
        return (before != after).then(|| (before.clone(), after.clone()));
    };
    let mut was = Map::new();
    let mut now = Map::new();
    for (name, value) in new {
        let previous = old.get(name).unwrap_or(&Value::Null);
        if previous != value {
            was.insert(name.clone(), previous.clone());
            now.insert(name.clone(), value.clone());
        }
    }
    (!now.is_empty()).then_some((Value::Object(was), Value::Object(now)))
}
