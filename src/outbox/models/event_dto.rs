use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use super::event::OutboxEvent;
use crate::shared::ids::{OutboxEventId, TenantId};

/// Body of the webhook POSTed to LyHost. LyHost ignores an `eventId` it has already seen.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookEvent {
    pub event_id: OutboxEventId,
    #[serde(rename = "type")]
    pub kind: String,
    pub tenant_id: TenantId,
    pub occurred_at: DateTime<Utc>,
    pub data: Value,
}

impl From<&OutboxEvent> for WebhookEvent {
    fn from(event: &OutboxEvent) -> Self {
        Self {
            event_id: event.id,
            kind: event.kind.clone(),
            tenant_id: event.tenant_id,
            occurred_at: event.created_at,
            data: event.payload.clone(),
        }
    }
}
