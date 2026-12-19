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
    Config::from_lookup(|name| match name {
        "DATABASE_URL" => Some("postgres://unused".into()),
        "LYHOST_JWT_SECRET" => Some(JWT_SECRET.into()),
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

/// The service key test apps accept, from [`app_with_service_key`].
pub const SERVICE_KEY: &str = "test-service-key";

/// The app with service calls turned on, accepting [`SERVICE_KEY`].
pub fn app_with_service_key(pool: PgPool) -> Router {
    let mut config = config();
    config.service_key = Some(SERVICE_KEY.into());
    app::router(AppState {
        pool,
        config: Arc::new(config),
    })
}

/// A request from the LyHost backend for `tenant`, with a JSON body when given.
pub fn service_call(
    method: &str,
    uri: &str,
    key: &str,
    tenant: Uuid,
    body: Option<Value>,
) -> Request<Body> {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("x-service-key", key)
        .header("x-tenant-id", tenant.to_string())
        .header("x-actor-id", Uuid::now_v7().to_string())
        .header("x-actor-email", "Backend@LyHost.co");
    match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .expect("request builds")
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

/// Who sends a request in a route test: a signed token and its tenant.
#[derive(Debug, Clone)]
pub struct Caller {
    pub token: String,
    pub tenant: Uuid,
}

impl Caller {
    fn from_claims(claims: Value) -> Self {
        let tenant = claims["tenantId"]
            .as_str()
            .and_then(|id| id.parse().ok())
            .expect("claims have a tenant");
        Self {
            token: sign(&claims),
            tenant,
        }
    }

    /// Another user of the same tenant, with these permissions tenant-wide.
    pub fn colleague(&self, permissions: &[&str]) -> Caller {
        let mut claims = staff_claims();
        claims["tenantId"] = json!(self.tenant);
        claims["roleAssignments"] = json!([assignment(permissions, json!({"type": "TENANT"}))]);
        Caller::from_claims(claims)
    }
}

/// The owner of a new tenant: every permission.
pub fn owner() -> Caller {
    let mut claims = staff_claims();
    claims["isOwner"] = json!(true);
    Caller::from_claims(claims)
}

/// A request with the caller's token, and a JSON body when given.
pub fn call(method: &str, uri: &str, caller: &Caller, body: Option<Value>) -> Request<Body> {
    call_with_headers(method, uri, caller, body, &[])
}

/// A request with the caller's token and the given extra headers, e.g. an
/// `Idempotency-Key`.
pub fn call_with_headers(
    method: &str,
    uri: &str,
    caller: &Caller,
    body: Option<Value>,
    headers: &[(&str, &str)],
) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {}", caller.token));
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    match body {
        Some(body) => builder
            .body(Body::from(body.to_string()))
            .expect("request builds"),
        None => builder.body(Body::empty()).expect("request builds"),
    }
}

/// Inserts an item straight into the table, for tests that only need one to exist.
pub async fn insert_item(
    pool: &PgPool,
    tenant: Uuid,
    category: &str,
    supplier: Option<&str>,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO items (id, tenant_id, sku, name, category_id, supplier_id, kind, unit)
         VALUES ($1, $2, $3, 'Agua', $4::uuid, $5::uuid, 'CONSUMABLE', 'bottle')",
    )
    .bind(id)
    .bind(tenant)
    .bind(id.to_string())
    .bind(category)
    .bind(supplier)
    .execute(pool)
    .await
    .expect("item inserts");
    id
}

impl Caller {
    /// Another user of the same tenant, with these permissions on these LyHost
    /// properties (`PROPERTY` scope).
    pub fn scoped_colleague(&self, permissions: &[&str], properties: &[&str]) -> Caller {
        let mut claims = staff_claims();
        claims["tenantId"] = json!(self.tenant);
        claims["roleAssignments"] = json!([assignment(
            permissions,
            json!({"type": "PROPERTY", "resourceIds": properties})
        )]);
        Caller::from_claims(claims)
    }
}

// ---------------------------------------------------------------- seeds

/// A category row, for items inserted straight into the table.
pub async fn seed_category(pool: &PgPool, tenant: Uuid) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO categories (id, tenant_id, name) VALUES ($1, $2, 'Cat')")
        .bind(id)
        .bind(tenant)
        .execute(pool)
        .await
        .unwrap();
    id
}

/// A location row, for tests that only need a place to put stock.
pub async fn seed_location(pool: &PgPool, tenant: Uuid, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query("INSERT INTO locations (id, tenant_id, kind, name) VALUES ($1, $2, 'SITE', $3)")
        .bind(id)
        .bind(tenant)
        .bind(name)
        .execute(pool)
        .await
        .unwrap();
    id
}

/// A location with the given LyHost property id, so a scoped caller can be
/// given a scope that reaches it.
pub async fn seed_scoped_location(pool: &PgPool, tenant: Uuid, external_id: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO locations (id, tenant_id, kind, name, external_source, external_type, external_id)
         VALUES ($1, $2, 'SITE', $3, 'lyhost', 'property', $4)",
    )
    .bind(id)
    .bind(tenant)
    .bind("Place")
    .bind(external_id)
    .execute(pool)
    .await
    .unwrap();
    id
}

/// An item row, for operations that need a specific kind or sale price.
pub async fn seed_item(
    pool: &PgPool,
    tenant: Uuid,
    category: Uuid,
    sku: &str,
    kind: &str,
    is_sellable: bool,
    sale_price: Option<&str>,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO items (id, tenant_id, sku, name, category_id, supplier_id, kind, is_sellable, sale_price, unit)
         VALUES ($1, $2, $3, $3, $4, NULL, $5, $6, CAST($7 AS numeric), 'unit')",
    )
    .bind(id)
    .bind(tenant)
    .bind(sku)
    .bind(category)
    .bind(kind)
    .bind(is_sellable)
    .bind(sale_price)
    .execute(pool)
    .await
    .unwrap();
    id
}

/// A stock level row.
pub async fn seed_level(pool: &PgPool, tenant: Uuid, item: Uuid, location: Uuid, quantity: i64) {
    sqlx::query(
        "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(tenant)
    .bind(item)
    .bind(location)
    .bind(quantity)
    .execute(pool)
    .await
    .unwrap();
}
