use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::outbox::models::event::OutboxEvent;
use crate::shared::ids::{OutboxEventId, TenantId};

struct EventRow {
    id: Uuid,
    tenant_id: Uuid,
    kind: String,
    payload: Value,
    attempts: i32,
    last_error: Option<String>,
    next_attempt_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    delivered_at: Option<DateTime<Utc>>,
    failed_at: Option<DateTime<Utc>>,
}

impl From<EventRow> for OutboxEvent {
    fn from(row: EventRow) -> Self {
        Self {
            id: OutboxEventId(row.id),
            tenant_id: TenantId(row.tenant_id),
            kind: row.kind,
            payload: row.payload,
            attempts: row.attempts,
            last_error: row.last_error,
            next_attempt_at: row.next_attempt_at,
            created_at: row.created_at,
            delivered_at: row.delivered_at,
            failed_at: row.failed_at,
        }
    }
}

/// The due pending rows, locked so two dispatchers don't take one.
pub async fn pending_batch(
    db: &mut PgConnection,
    limit: i64,
) -> Result<Vec<OutboxEvent>, sqlx::Error> {
    let rows = sqlx::query_as!(
        EventRow,
        r#"SELECT id, tenant_id, type AS kind, payload, attempts, last_error,
                   next_attempt_at, created_at, delivered_at, failed_at
         FROM outbox_events
         WHERE delivered_at IS NULL AND failed_at IS NULL
           AND next_attempt_at <= now()
         ORDER BY next_attempt_at, id
         FOR UPDATE SKIP LOCKED
         LIMIT $1"#,
        limit,
    )
    .fetch_all(&mut *db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

pub async fn insert(db: &mut PgConnection, event: &OutboxEvent) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "INSERT INTO outbox_events
             (id, tenant_id, type, payload, attempts, last_error, next_attempt_at, created_at, delivered_at, failed_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        event.id.0,
        event.tenant_id.0,
        event.kind,
        event.payload,
        event.attempts,
        event.last_error,
        event.next_attempt_at,
        event.created_at,
        event.delivered_at,
        event.failed_at,
    )
    .execute(&mut *db)
    .await?;
    Ok(())
}

pub async fn update(db: &mut PgConnection, event: &OutboxEvent) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE outbox_events
         SET attempts = $2, last_error = $3, next_attempt_at = $4,
             delivered_at = $5, failed_at = $6
         WHERE id = $1 AND tenant_id = $7",
        event.id.0,
        event.attempts,
        event.last_error,
        event.next_attempt_at,
        event.delivered_at,
        event.failed_at,
        event.tenant_id.0,
    )
    .execute(&mut *db)
    .await?;
    Ok(())
}
