use std::time::Duration;

use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Client;
use serde::Serialize;
use sha2::Sha256;
use sqlx::{PgConnection, PgPool};
use tokio::sync::watch;
use tracing::warn;

use crate::{
    config::WebhookConfig,
    outbox::{models::event::OutboxEvent, models::event_dto::WebhookEvent, repos},
};

pub async fn dispatch_once(
    pool: &PgPool,
    client: &Client,
    webhook: &WebhookConfig,
) -> Result<usize, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let events = repos::event::pending_batch(&mut tx, 50).await?;
    let count = events.len();
    for mut event in events {
        deliver_one(&mut tx, client, webhook, &mut event).await?;
    }
    tx.commit().await?;
    Ok(count)
}

enum Outcome {
    Delivered,
    Retry(String),
    Rejected(String),
}

async fn deliver_one(
    tx: &mut PgConnection,
    client: &Client,
    webhook: &WebhookConfig,
    event: &mut OutboxEvent,
) -> Result<(), sqlx::Error> {
    let webhook_event = WebhookEvent::from(&*event);
    let body = to_json(&webhook_event)?;
    let signature = sign(&webhook.secret, &body);
    let outcome = match client
        .post(&webhook.url)
        .header("Content-Type", "application/json")
        .header("X-Signature", signature)
        .body(body)
        .send()
        .await
    {
        Ok(response) => match response.status() {
            status if status.is_success() => Outcome::Delivered,
            status if matches!(status.as_u16(), 408 | 429) || status.is_server_error() => {
                Outcome::Retry(format!("HTTP {}", status.as_u16()))
            }
            status if status.is_client_error() => {
                Outcome::Rejected(format!("HTTP {}", status.as_u16()))
            }
            status => Outcome::Retry(format!("HTTP {}", status.as_u16())),
        },
        Err(error) => Outcome::Retry(format!("request failed: {error}")),
    };
    let now = Utc::now();
    let transition = match outcome {
        Outcome::Delivered => event.mark_delivered(now),
        Outcome::Retry(error) => event.mark_failed(error, now),
        Outcome::Rejected(error) => event.mark_rejected(error, now),
    };
    transition.map_err(|error| sqlx::Error::InvalidArgument(error.to_string()))?;
    repos::event::update(tx, event).await
}

fn to_json(value: &impl Serialize) -> Result<Vec<u8>, sqlx::Error> {
    serde_json::to_vec(value)
        .map_err(|error| sqlx::Error::InvalidArgument(format!("webhook event: {error}")))
}

/// The lowercase hex HMAC-SHA256 of the exact request body.
fn sign(secret: &str, body: &[u8]) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length");
    mac.update(body);
    let bytes = mac.finalize().into_bytes();
    let mut hex = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Polls the dispatcher: every few seconds, deliver what is due, and
/// stop when `shutdown` says so.
pub async fn run(pool: &PgPool, webhook: &WebhookConfig, mut shutdown: watch::Receiver<bool>) {
    let client = match Client::builder().timeout(Duration::from_secs(10)).build() {
        Ok(client) => client,
        Err(error) => {
            warn!(%error, "webhook client could not be built");
            return;
        }
    };
    loop {
        if *shutdown.borrow() {
            break;
        }
        if let Err(error) = dispatch_once(pool, &client, webhook).await {
            warn!(%error, "dispatch pass failed");
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(5)) => {}
            _ = shutdown.changed() => break,
        }
    }
}
