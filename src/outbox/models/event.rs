use chrono::{DateTime, TimeDelta, Utc};
use serde_json::Value;

use crate::shared::{
    error::DomainError,
    ids::{OutboxEventId, TenantId},
};

/// Longest wait, in seconds, between two delivery attempts.
pub const MAX_BACKOFF_SECONDS: i64 = 3600;

/// Attempts before delivery is given up: about 9 hours with the backoff.
pub const MAX_ATTEMPTS: i32 = 20;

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
    /// Set when delivery is given up. The event is kept for inspection.
    pub failed_at: Option<DateTime<Utc>>,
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
            failed_at: None,
        }
    }

    /// Neither delivered nor given up: the dispatcher still owns it.
    pub fn is_pending(&self) -> bool {
        self.delivered_at.is_none() && self.failed_at.is_none()
    }

    pub fn mark_delivered(&mut self, now: DateTime<Utc>) -> Result<(), DomainError> {
        self.ensure_pending()?;
        self.attempts = self.attempts.saturating_add(1);
        self.last_error = None;
        self.delivered_at = Some(now);
        Ok(())
    }

    /// A failure worth retrying (timeout, 5xx, 408, 429). Waits 2, 4, 8...
    /// seconds between attempts, up to one hour, and gives up after
    /// [`MAX_ATTEMPTS`].
    pub fn mark_failed(
        &mut self,
        error: impl Into<String>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.ensure_pending()?;
        self.attempts = self.attempts.saturating_add(1);
        self.last_error = Some(error.into());
        if self.attempts >= MAX_ATTEMPTS {
            self.failed_at = Some(now);
            return Ok(());
        }
        let seconds = 2_i64
            .saturating_pow(self.attempts.unsigned_abs())
            .min(MAX_BACKOFF_SECONDS);
        self.next_attempt_at = now + TimeDelta::seconds(seconds);
        Ok(())
    }

    /// The receiver will never accept this event (any other 4xx): give up now.
    pub fn mark_rejected(
        &mut self,
        error: impl Into<String>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        self.ensure_pending()?;
        self.attempts = self.attempts.saturating_add(1);
        self.last_error = Some(error.into());
        self.failed_at = Some(now);
        Ok(())
    }

    /// An event has one outcome: once delivered or given up, it doesn't change.
    /// Checked before any field is touched, so a refused call leaves it as it was.
    fn ensure_pending(&self) -> Result<(), DomainError> {
        if self.delivered_at.is_some() {
            return Err(DomainError::rule("The event was already delivered"));
        }
        if self.failed_at.is_some() {
            return Err(DomainError::rule("The event was already given up"));
        }
        Ok(())
    }
}
