//! Tests for the restock preview and the restock.

use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Caller, Reply, SERVICE_KEY, app, app_with_service_key, call_with_headers, owner, seed_category,
    seed_item, seed_location, send, service_call,
};

fn request(
    caller: &Caller,
    method: &str,
    uri: &str,
    body: Option<Value>,
    key: Option<&str>,
) -> Request<axum::body::Body> {
    let mut headers: Vec<(&str, &str)> = Vec::new();
    if let Some(key) = key {
        headers.push(("Idempotency-Key", key));
    }
    call_with_headers(method, uri, caller, body, &headers)
}

async fn get(pool: &PgPool, uri: &str, caller: &Caller) -> Reply {
    send(app(pool.clone()), request(caller, "GET", uri, None, None)).await
}

async fn post(pool: &PgPool, uri: &str, caller: &Caller, body: Value, key: Option<&str>) -> Reply {
    send(
        app(pool.clone()),
        request(caller, "POST", uri, Some(body), key),
    )
    .await
}

async fn set_level(
    pool: &PgPool,
    tenant: Uuid,
    item: Uuid,
    location: Uuid,
    quantity: i64,
    target: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity, target_quantity)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(tenant)
    .bind(item)
    .bind(location)
    .bind(quantity)
    .bind(target.map(rust_decimal::Decimal::from))
    .execute(pool)
    .await
    .unwrap();
}

async fn parent_and_child(pool: &PgPool, tenant: Uuid) -> (Uuid, Uuid) {
    let parent = seed_location(pool, tenant, "Hotel").await;
    let child = seed_location(pool, tenant, "Room").await;
    sqlx::query("UPDATE locations SET parent_id = $1 WHERE id = $2")
        .bind(parent)
        .bind(child)
        .execute(pool)
        .await
        .unwrap();
    (parent, child)
}

#[sqlx::test]
async fn restock_preview_returns_short_lines_limited_by_the_source(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 2, None).await;

    let reply = get(
        &pool,
        &format!("/v1/locations/{child}/restock-preview"),
        &owner,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["data"]["location"]["id"], child.to_string());
    assert_eq!(reply.body["data"]["source"]["id"], parent.to_string());
    let lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["item"]["name"], "AGUA-600");
    assert_eq!(lines[0]["quantity"], "1.000");
    assert_eq!(lines[0]["targetQuantity"], "5.000");
    assert_eq!(lines[0]["shortage"], "4.000");
    assert_eq!(lines[0]["available"], "2.000");
    assert_eq!(lines[0]["toMove"], "2.000");
}

#[sqlx::test]
async fn restock_moves_what_the_source_can_cover(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 2, None).await;

    let reply = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &owner,
        json!({}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let operation = &reply.body["data"]["operation"];
    assert_eq!(operation["type"], "RESTOCK");
    let lines = operation["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["quantity"], "2.000");
    assert_eq!(lines[0]["fromLocationId"], parent.to_string());
    assert_eq!(lines[0]["toLocationId"], child.to_string());
    assert_eq!(lines[0]["type"], "TRANSFER");
    let preview_lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(preview_lines[0]["quantity"], "3.000");
    assert_eq!(preview_lines[0]["shortage"], "2.000");
    assert_eq!(preview_lines[0]["available"], "0");
    assert_eq!(preview_lines[0]["toMove"], "0");

    let (child_quantity, parent_quantity): (rust_decimal::Decimal, rust_decimal::Decimal) =
        sqlx::query_as(
            "SELECT
                 (SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $2),
                 (SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $3)",
        )
        .bind(item)
        .bind(child)
        .bind(parent)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(child_quantity, rust_decimal::Decimal::from(3));
    assert_eq!(parent_quantity, rust_decimal::Decimal::ZERO);
}

#[sqlx::test]
async fn restock_replays_the_stored_operation(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 2, None).await;

    let first = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &owner,
        json!({}),
        Some("k1"),
    )
    .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    let operation_id = first.body["data"]["operation"]["id"].clone();

    let second = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &owner,
        json!({}),
        Some("k1"),
    )
    .await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["data"]["operation"]["id"], operation_id);
    let lines = second.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines[0]["quantity"], "3.000");
}

#[sqlx::test]
async fn restock_conflicts_with_a_used_key(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, _child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, _child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 2, None).await;

    let sale = post(
        &pool,
        "/v1/operations",
        &owner,
        json!({"type": "RECEIPT", "lines": [{"itemId": item.to_string(), "quantity": "1", "toLocationId": _child.to_string()}]}),
        Some("k1"),
    )
    .await;
    assert_eq!(sale.status, StatusCode::CREATED, "{}", sale.body);

    let restock = post(
        &pool,
        &format!("/v1/locations/{_child}/restock"),
        &owner,
        json!({}),
        Some("k1"),
    )
    .await;
    assert_eq!(restock.status, StatusCode::CONFLICT, "{}", restock.body);
    assert_eq!(restock.body["code"], "IDEMPOTENCY_KEY_TAKEN");
}

#[sqlx::test]
async fn restock_preview_without_a_source_is_a_rule_violation(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let root = seed_location(&pool, tenant, "Room").await;

    let reply = get(
        &pool,
        &format!("/v1/locations/{root}/restock-preview"),
        &owner,
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn restock_preview_keeps_a_line_the_source_cannot_cover(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;

    let reply = get(
        &pool,
        &format!("/v1/locations/{child}/restock-preview"),
        &owner,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["shortage"], "4.000");
    assert_eq!(lines[0]["available"], "0");
    assert_eq!(lines[0]["toMove"], "0");

    let parent_stock: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM stock_levels WHERE item_id = $1 AND location_id = $2",
    )
    .bind(item)
    .bind(parent)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(parent_stock, 0);
}

#[sqlx::test]
async fn restock_preview_uses_the_configured_source_before_the_parent(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let store = seed_location(&pool, tenant, "Store").await;
    sqlx::query("UPDATE locations SET restock_from_location_id = $1 WHERE id = $2")
        .bind(store)
        .bind(child)
        .execute(&pool)
        .await
        .unwrap();
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 2, None).await;
    set_level(&pool, tenant, item, store, 4, None).await;

    let reply = get(
        &pool,
        &format!("/v1/locations/{child}/restock-preview"),
        &owner,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["data"]["source"]["id"], store.to_string());
    assert_eq!(reply.body["data"]["lines"][0]["available"], "4.000");
}

#[sqlx::test]
async fn restock_can_take_an_explicit_source(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let store = seed_location(&pool, tenant, "Store").await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 4, None).await;
    set_level(&pool, tenant, item, store, 3, None).await;

    let reply = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &owner,
        json!({"sourceLocationId": store.to_string()}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let lines = reply.body["data"]["operation"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["fromLocationId"], store.to_string());
    assert_eq!(lines[0]["quantity"], "3.000");

    let (child_quantity, parent_quantity, store_quantity): (
        rust_decimal::Decimal,
        rust_decimal::Decimal,
        rust_decimal::Decimal,
    ) = sqlx::query_as(
        "SELECT
             (SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $2),
             (SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $3),
             (SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $4)",
    )
    .bind(item)
    .bind(child)
    .bind(parent)
    .bind(store)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(child_quantity, rust_decimal::Decimal::from(4));
    assert_eq!(parent_quantity, rust_decimal::Decimal::from(4));
    assert_eq!(store_quantity, rust_decimal::Decimal::ZERO);
}

#[sqlx::test]
async fn restock_with_nothing_to_move_does_not_claim_the_key(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;

    let reply = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &owner,
        json!({}),
        Some("nothing-yet"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(reply.body["data"]["operation"].is_null());
    let lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["toMove"], "0");
    let operations: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_operations")
        .fetch_one(&pool)
        .await
        .unwrap();
    let movements: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_movements")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(operations, 0);
    assert_eq!(movements, 0);

    sqlx::query(
        "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity) VALUES ($1, $2, $3, 2)",
    )
    .bind(tenant)
    .bind(item)
    .bind(parent)
    .execute(&pool)
    .await
    .unwrap();
    let reply = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &owner,
        json!({}),
        Some("nothing-yet"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(reply.body["data"]["operation"]["type"], "RESTOCK");
}

#[sqlx::test]
async fn restock_replay_is_limited_to_the_stored_scope(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let destination = crate::common::http::seed_scoped_location(&pool, tenant, "p1").await;
    let source = seed_location(&pool, tenant, "Store").await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, destination, 1, Some(5)).await;
    set_level(&pool, tenant, item, source, 2, None).await;

    let first = post(
        &pool,
        &format!("/v1/locations/{destination}/restock"),
        &owner,
        json!({"sourceLocationId": source.to_string()}),
        Some("k1"),
    )
    .await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);

    let staff = owner.scoped_colleague(&["INVENTORY_MOVEMENT_CREATE"], &["p1"]);
    let replay = post(
        &pool,
        &format!("/v1/locations/{destination}/restock"),
        &staff,
        json!({"sourceLocationId": source.to_string()}),
        Some("k1"),
    )
    .await;
    assert_eq!(replay.status, StatusCode::NOT_FOUND, "{}", replay.body);
    assert_eq!(replay.body["code"], "LOCATION_NOT_FOUND");
}

#[sqlx::test]
async fn restock_source_must_be_reachable_and_not_the_destination(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let destination = crate::common::http::seed_scoped_location(&pool, tenant, "p1").await;
    let source = seed_location(&pool, tenant, "Store").await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, destination, 1, Some(5)).await;
    set_level(&pool, tenant, item, source, 2, None).await;

    let staff = owner.scoped_colleague(&["INVENTORY_MOVEMENT_CREATE"], &["p1"]);
    let reply = post(
        &pool,
        &format!("/v1/locations/{destination}/restock"),
        &staff,
        json!({"sourceLocationId": source.to_string()}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");

    let reply = post(
        &pool,
        &format!("/v1/locations/{destination}/restock"),
        &owner,
        json!({"sourceLocationId": destination.to_string()}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn restock_and_preview_check_permissions_and_audit_nothing(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 2, None).await;

    let viewer = owner.colleague(&["INVENTORY_VIEW"]);
    let preview = get(
        &pool,
        &format!("/v1/locations/{child}/restock-preview"),
        &viewer,
    )
    .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.body);

    let reply = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &viewer,
        json!({}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);

    let reply = post(
        &pool,
        &format!("/v1/locations/{child}/restock"),
        &owner,
        json!({}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(audits, 0);
}

#[sqlx::test]
async fn restock_without_a_source_is_a_rule_violation(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let root = seed_location(&pool, tenant, "Room").await;

    let reply = post(
        &pool,
        &format!("/v1/locations/{root}/restock"),
        &owner,
        json!({}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn a_service_key_cannot_restock(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let (parent, child) = parent_and_child(&pool, tenant).await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    set_level(&pool, tenant, item, child, 1, Some(5)).await;
    set_level(&pool, tenant, item, parent, 2, None).await;

    let reply = send(
        app_with_service_key(pool.clone()),
        service_call(
            "POST",
            &format!("/v1/locations/{child}/restock"),
            SERVICE_KEY,
            tenant,
            Some(json!({})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
    let moved: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_operations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(moved, 0);
}
