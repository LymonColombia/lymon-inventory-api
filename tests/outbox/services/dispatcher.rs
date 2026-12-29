use std::time::Duration;

use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::mocks::WebhookMock;
use lymon_inventory_api::{
    config::WebhookConfig,
    outbox::{
        models::event::{MAX_ATTEMPTS, OutboxEvent},
        models::event_dto::WebhookEvent,
        repos::event as outbox_event_repo,
        services::dispatcher,
    },
    shared::ids::{OutboxEventId, TenantId},
};

fn event(payload: Value) -> OutboxEvent {
    OutboxEvent::new(TenantId::new(), "LOW_STOCK_CROSSED", payload)
}

async fn seed_event(pool: &PgPool, event: &OutboxEvent) {
    let mut conn = pool.acquire().await.unwrap();
    outbox_event_repo::insert(&mut conn, event).await.unwrap();
}

async fn event_row(
    pool: &PgPool,
    id: Uuid,
) -> (
    Option<DateTime<Utc>>,
    Option<String>,
    i32,
    Option<DateTime<Utc>>,
) {
    sqlx::query_as(
        "SELECT delivered_at, last_error, attempts, failed_at
         FROM outbox_events WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap()
}

fn expected_signature(event: &OutboxEvent, secret: &str) -> String {
    let webhook_event = WebhookEvent::from(event);
    let body = serde_json::to_vec(&webhook_event).unwrap();
    sign(secret, &body)
}

fn sign(secret: &str, body: &[u8]) -> String {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;

    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body);
    let bytes = mac.finalize().into_bytes();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

type StoredRow = (
    Uuid,
    Uuid,
    String,
    Value,
    i32,
    Option<String>,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

async fn load_event(pool: &PgPool, id: Uuid) -> OutboxEvent {
    let row: StoredRow = sqlx::query_as(
        "SELECT id, tenant_id, type, payload, attempts, last_error,
                next_attempt_at, created_at, delivered_at, failed_at
         FROM outbox_events WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .unwrap();
    OutboxEvent {
        id: OutboxEventId(row.0),
        tenant_id: TenantId(row.1),
        kind: row.2,
        payload: row.3,
        attempts: row.4,
        last_error: row.5,
        next_attempt_at: row.6,
        created_at: row.7,
        delivered_at: row.8,
        failed_at: row.9,
    }
}

struct Webhook {
    mock: WebhookMock,
    config: WebhookConfig,
    client: Client,
}

impl Webhook {
    async fn start(status: StatusCode) -> Self {
        let mock = WebhookMock::start().await;
        mock.set_status(status);
        let config = WebhookConfig {
            url: mock.url().to_string(),
            secret: "s3cret".into(),
        };
        let client = Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        Self {
            mock,
            config,
            client,
        }
    }

    async fn dispatch(&self, pool: &PgPool) -> usize {
        dispatcher::dispatch_once(pool, &self.client, &self.config)
            .await
            .unwrap()
    }
}

async fn make_due(pool: &PgPool, id: Uuid) {
    sqlx::query(
        "UPDATE outbox_events SET next_attempt_at = now() - interval '1 second' WHERE id = $1",
    )
    .bind(id)
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn a_delivered_event_is_posted_and_marked(pool: PgPool) {
    let webhook = Webhook::start(StatusCode::OK).await;
    let event = event(json!({"threshold": "LOCATION"}));
    seed_event(&pool, &event).await;

    assert_eq!(webhook.dispatch(&pool).await, 1);

    let requests = webhook.mock.requests();
    assert_eq!(requests.len(), 1);
    let stored = load_event(&pool, event.id.0).await;
    assert_eq!(
        requests[0]
            .headers
            .get("x-signature")
            .and_then(|value| value.to_str().ok()),
        Some(expected_signature(&stored, "s3cret").as_str())
    );
    assert_eq!(
        requests[0]
            .headers
            .get("content-type")
            .and_then(|value| value.to_str().ok()),
        Some("application/json")
    );
    assert_eq!(
        requests[0].body,
        serde_json::to_value(WebhookEvent::from(&stored)).unwrap()
    );

    let (delivered_at, last_error, attempts, failed_at) = event_row(&pool, event.id.0).await;
    assert!(delivered_at.is_some());
    assert_eq!(last_error, None);
    assert_eq!(attempts, 1);
    assert_eq!(failed_at, None);
}

#[sqlx::test]
async fn a_500_schedules_a_retry_and_the_next_dispatch_sends_nothing(pool: PgPool) {
    let webhook = Webhook::start(StatusCode::INTERNAL_SERVER_ERROR).await;
    let event = event(json!({"threshold": "LOCATION"}));
    seed_event(&pool, &event).await;

    assert_eq!(webhook.dispatch(&pool).await, 1);
    assert_eq!(webhook.mock.requests().len(), 1);

    let (delivered_at, last_error, attempts, failed_at) = event_row(&pool, event.id.0).await;
    assert_eq!(delivered_at, None);
    assert_eq!(last_error.as_deref(), Some("HTTP 500"));
    assert_eq!(attempts, 1);
    assert_eq!(failed_at, None);
    assert_eq!(webhook.dispatch(&pool).await, 0);
    assert_eq!(webhook.mock.requests().len(), 1);

    make_due(&pool, event.id.0).await;
    webhook.mock.set_status(StatusCode::OK);
    assert_eq!(webhook.dispatch(&pool).await, 1);
    assert_eq!(webhook.mock.requests().len(), 2);
    let (delivered_at, last_error, attempts, failed_at) = event_row(&pool, event.id.0).await;
    assert!(delivered_at.is_some());
    assert_eq!(last_error, None);
    assert_eq!(attempts, 2);
    assert_eq!(failed_at, None);
}

#[sqlx::test]
async fn a_429_retries(pool: PgPool) {
    let webhook = Webhook::start(StatusCode::TOO_MANY_REQUESTS).await;
    let event = event(json!({"threshold": "LOCATION"}));
    seed_event(&pool, &event).await;

    assert_eq!(webhook.dispatch(&pool).await, 1);
    assert_eq!(webhook.mock.requests().len(), 1);
    let (delivered_at, last_error, attempts, failed_at) = event_row(&pool, event.id.0).await;
    assert_eq!(delivered_at, None);
    assert_eq!(last_error.as_deref(), Some("HTTP 429"));
    assert_eq!(attempts, 1);
    assert_eq!(failed_at, None);
}

#[sqlx::test]
async fn a_400_is_rejected_immediately(pool: PgPool) {
    let webhook = Webhook::start(StatusCode::BAD_REQUEST).await;
    let event = event(json!({"threshold": "LOCATION"}));
    seed_event(&pool, &event).await;

    assert_eq!(webhook.dispatch(&pool).await, 1);
    assert_eq!(webhook.mock.requests().len(), 1);
    let (delivered_at, last_error, attempts, failed_at) = event_row(&pool, event.id.0).await;
    assert_eq!(delivered_at, None);
    assert_eq!(last_error.as_deref(), Some("HTTP 400"));
    assert_eq!(attempts, 1);
    assert!(failed_at.is_some());

    assert_eq!(webhook.dispatch(&pool).await, 0);
    assert_eq!(webhook.mock.requests().len(), 1);
}

#[sqlx::test]
async fn an_event_reaching_max_attempts_is_given_up(pool: PgPool) {
    let webhook = Webhook::start(StatusCode::INTERNAL_SERVER_ERROR).await;
    let mut event = event(json!({"threshold": "LOCATION"}));
    event.attempts = MAX_ATTEMPTS - 1;
    seed_event(&pool, &event).await;

    assert_eq!(webhook.dispatch(&pool).await, 1);
    assert_eq!(webhook.mock.requests().len(), 1);
    let (delivered_at, last_error, attempts, failed_at) = event_row(&pool, event.id.0).await;
    assert_eq!(delivered_at, None);
    assert_eq!(last_error.as_deref(), Some("HTTP 500"));
    assert_eq!(attempts, MAX_ATTEMPTS);
    assert!(failed_at.is_some());
}

#[sqlx::test]
async fn events_not_due_or_already_finished_are_skipped(pool: PgPool) {
    let mut future = event(json!({"threshold": "LOCATION"}));
    future.next_attempt_at = Utc::now() + chrono::TimeDelta::seconds(3600);
    seed_event(&pool, &future).await;
    let mut done = event(json!({"threshold": "LOCATION"}));
    done.mark_rejected("HTTP 400", Utc::now()).unwrap();
    seed_event(&pool, &done).await;

    let webhook = Webhook::start(StatusCode::OK).await;
    assert_eq!(webhook.dispatch(&pool).await, 0);
    assert!(webhook.mock.requests().is_empty());
}
