//! Build the app, sign LyHost tokens, and send requests through the router.
//!
//! Tests that need Postgres take a pool from `#[sqlx::test]`, which creates a
//! throwaway database with the migrations applied. Tests that don't use
//! [`offline_pool`].

use std::{sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode},
};
use chrono::Utc;
use http_body_util::BodyExt;
use jsonwebtoken::{EncodingKey, Header, encode};
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use tower::ServiceExt;
use uuid::Uuid;

use lymon_inventory_api::{
    app::{self, AppState},
    config::Config,
};

/// The secret test tokens are signed with.
pub const JWT_SECRET: &str = "test-secret";

pub fn config() -> Config {
    config_with(false)
}

pub fn config_with(legacy_permissions: bool) -> Config {
    Config::from_lookup(|name| match name {
        "DATABASE_URL" => Some("postgres://unused".into()),
        "LYHOST_JWT_SECRET" => Some(JWT_SECRET.into()),
        "LEGACY_PERMISSIONS" => Some(legacy_permissions.to_string()),
        _ => None,
    })
    .expect("test config is valid")
}

pub fn state(pool: PgPool) -> AppState {
    AppState {
        pool,
        config: Arc::new(config()),
    }
}

pub fn app(pool: PgPool) -> Router {
    app::router(state(pool))
}

/// A pool that never connects: for tests that don't touch the database, and
/// to see how the API behaves when Postgres is down.
pub fn offline_pool() -> PgPool {
    PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(300))
        .connect_lazy("postgres://inventory:inventory@127.0.0.1:1/offline")
        .expect("lazy pool")
}

/// Claims of a LyHost staff access token with no permissions. Tests add the
/// role assignments they need.
pub fn staff_claims() -> Value {
    let now = Utc::now().timestamp();
    json!({
        "userId": Uuid::now_v7(),
        "email": "Staff@Lymon.co",
        "tenantId": Uuid::now_v7(),
        "activePlan": "PRO",
        "isOwner": false,
        "emailVerified": true,
        "roleAssignments": [],
        "trialEndsAt": null,
        "iat": now,
        "exp": now + 15 * 60,
    })
}

/// One role assignment, as LyHost puts it in the token.
pub fn assignment(permissions: &[&str], scope: Value) -> Value {
    json!({
        "roleId": Uuid::now_v7(),
        "roleName": "Staff",
        "permissions": permissions,
        "scope": scope,
    })
}

pub fn sign(claims: &Value) -> String {
    sign_with(claims, JWT_SECRET)
}

pub fn sign_with(claims: &Value, secret: &str) -> String {
    encode(
        &Header::default(),
        claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .expect("token signs")
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// The JSON body, or `Value::Null` when there is none.
    pub body: Value,
}

pub async fn send(app: Router, request: Request<Body>) -> Reply {
    let response = app.oneshot(request).await.expect("router never fails");
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body reads")
        .to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
    };
    Reply {
        status,
        headers,
        body,
    }
}

pub fn get(uri: &str) -> Request<Body> {
    Request::get(uri)
        .body(Body::empty())
        .expect("request builds")
}
