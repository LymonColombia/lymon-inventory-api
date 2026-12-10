use chrono::{TimeDelta, Utc};
use serde_json::Value;

use lymon_inventory_api::{
    outbox::models::event::{MAX_BACKOFF_SECONDS, OutboxEvent},
    shared::ids::TenantId,
};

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
