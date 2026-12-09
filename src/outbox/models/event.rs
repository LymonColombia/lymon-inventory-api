use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;

use crate::shared::ids::{OutboxEventId, TenantId};

const MAX_BACKOFF_SECONDS: i64 = 3600;

/// A notification waiting to be delivered to LyHost.
#[derive(Debug, Clone)]
pub struct OutboxEvent {
    /// Sent as `eventId`, so the receiver can ignore repeats.
    pub id: OutboxEventId,
    pub tenant_id: TenantId,
    /// Column `type`, such as `LOW_STOCK_CROSSED`.
    pub kind: String,
    pub payload: Value,
    pub attempts: i32,
    pub last_error: Option<String>,
    pub next_attempt_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub delivered_at: Option<DateTime<Utc>>,
}

impl OutboxEvent {
    pub fn new(tenant_id: TenantId, kind: impl Into<String>, payload: Value) -> Self {
        let now = Utc::now();
        Self {
            id: OutboxEventId::new(),
            tenant_id,
            kind: kind.into(),
            payload,
            attempts: 0,
            last_error: None,
            next_attempt_at: now,
            created_at: now,
            delivered_at: None,
        }
    }

    pub fn mark_delivered(&mut self, now: DateTime<Utc>) {
        self.attempts = self.attempts.saturating_add(1);
        self.last_error = None;
        self.delivered_at = Some(now);
    }

    /// Waits 2, 4, 8... seconds between attempts, up to one hour.
    pub fn mark_failed(&mut self, error: impl Into<String>, now: DateTime<Utc>) {
        self.attempts = self.attempts.saturating_add(1);
        let seconds = 2_i64
            .saturating_pow(self.attempts.unsigned_abs())
            .min(MAX_BACKOFF_SECONDS);
        self.last_error = Some(error.into());
        self.next_attempt_at = now + TimeDelta::seconds(seconds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_doubles_and_is_capped() {
        let mut event = OutboxEvent::new(TenantId::new(), "LOW_STOCK_CROSSED", Value::Null);
        let now = Utc::now();
        event.mark_failed("timeout", now);
        assert_eq!(event.next_attempt_at - now, TimeDelta::seconds(2));
        event.mark_failed("timeout", now);
        assert_eq!(event.next_attempt_at - now, TimeDelta::seconds(4));
        event.attempts = 100;
        event.mark_failed("timeout", now);
        assert_eq!(
            event.next_attempt_at - now,
            TimeDelta::seconds(MAX_BACKOFF_SECONDS)
        );
    }
}
