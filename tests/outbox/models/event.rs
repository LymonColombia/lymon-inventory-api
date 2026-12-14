use chrono::{TimeDelta, Utc};
use serde_json::Value;

use lymon_inventory_api::{
    outbox::models::event::{MAX_ATTEMPTS, MAX_BACKOFF_SECONDS, OutboxEvent},
    shared::ids::TenantId,
};

fn event() -> OutboxEvent {
    OutboxEvent::new(TenantId::new(), "LOW_STOCK_CROSSED", Value::Null)
}

#[test]
fn backoff_doubles_and_is_capped() {
    let mut event = event();
    let now = Utc::now();
    event.mark_failed("timeout", now).unwrap();
    assert_eq!(event.next_attempt_at - now, TimeDelta::seconds(2));
    event.mark_failed("timeout", now).unwrap();
    assert_eq!(event.next_attempt_at - now, TimeDelta::seconds(4));
    event.attempts = 15;
    event.mark_failed("timeout", now).unwrap();
    assert_eq!(
        event.next_attempt_at - now,
        TimeDelta::seconds(MAX_BACKOFF_SECONDS)
    );
    assert!(event.is_pending());
}

#[test]
fn gives_up_after_the_last_attempt() {
    let mut event = event();
    let now = Utc::now();
    event.attempts = MAX_ATTEMPTS - 1;
    event.mark_failed("timeout", now).unwrap();
    assert_eq!(event.failed_at, Some(now));
    assert!(!event.is_pending());
}

#[test]
fn a_rejected_event_is_given_up_at_once() {
    let mut event = event();
    let now = Utc::now();
    event.mark_rejected("400 unknown tenant", now).unwrap();
    assert_eq!((event.attempts, event.failed_at), (1, Some(now)));
    assert_eq!(event.last_error.as_deref(), Some("400 unknown tenant"));
}

#[test]
fn an_event_keeps_its_first_outcome() {
    let now = Utc::now();

    let mut rejected = event();
    rejected.mark_rejected("400 unknown tenant", now).unwrap();
    let before = (rejected.attempts, rejected.last_error.clone());
    assert!(rejected.mark_delivered(now).is_err());
    assert!(rejected.mark_failed("timeout", now).is_err());
    assert_eq!((rejected.attempts, rejected.last_error.clone()), before);
    assert_eq!(rejected.delivered_at, None);

    let mut delivered = event();
    delivered.mark_delivered(now).unwrap();
    assert!(delivered.mark_rejected("400", now).is_err());
    assert_eq!((delivered.attempts, delivered.failed_at), (1, None));
}
