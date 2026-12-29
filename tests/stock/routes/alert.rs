use axum::http::StatusCode;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Reply, app, call, call_with_headers, owner, seed_category, seed_item, seed_location,
    seed_scoped_location, send,
};

async fn seed_level(
    pool: &PgPool,
    tenant: Uuid,
    item: Uuid,
    location: Uuid,
    quantity: i64,
    min_stock: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity, min_stock)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(tenant)
    .bind(item)
    .bind(location)
    .bind(quantity)
    .bind(min_stock.map(rust_decimal::Decimal::from))
    .execute(pool)
    .await
    .unwrap();
}

async fn seeded(pool: &PgPool, tenant: Uuid) -> (Uuid, Uuid, Uuid, Uuid, Uuid) {
    let category = seed_category(pool, tenant).await;
    let item = seed_item(
        pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    let a = seed_location(pool, tenant, "A").await;
    let b = seed_location(pool, tenant, "B").await;
    let c = seed_location(pool, tenant, "C").await;
    seed_level(pool, tenant, item, a, 1, Some(2)).await;
    seed_level(pool, tenant, item, b, 3, Some(2)).await;
    seed_level(pool, tenant, item, c, 0, None).await;
    (category, item, a, b, c)
}

async fn seed_stock(
    pool: &PgPool,
    tenant: Uuid,
    quantity: i64,
    min_stock: Option<i64>,
) -> (Uuid, Uuid) {
    let category = seed_category(pool, tenant).await;
    let item = seed_item(
        pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    let a = seed_location(pool, tenant, "A").await;
    seed_level(pool, tenant, item, a, quantity, min_stock).await;
    (item, a)
}

async fn get(pool: &PgPool, caller: &crate::common::http::Caller, uri: &str) -> Reply {
    send(app(pool.clone()), call("GET", uri, caller, None)).await
}

#[sqlx::test]
async fn low_stock_lists_only_levels_at_or_below_their_threshold(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    seeded(&pool, tenant).await;

    let reply = get(&pool, &owner, "/v1/alerts/low-stock").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["item"]["name"], "AGUA-600");
    assert_eq!(items[0]["location"]["name"], "A");
    assert_eq!(items[0]["quantity"], "1.000");
    assert_eq!(items[0]["minStock"], "2.000");
    assert_eq!(items[0]["lowStock"], true);
    assert_eq!(items[0]["shortage"], "0");
}

#[sqlx::test]
async fn low_stock_filters_by_location_id(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (_category, _item, a, b, _c) = seeded(&pool, tenant).await;

    let reply = get(
        &pool,
        &owner,
        &format!("/v1/alerts/low-stock?locationId={b}"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["data"]["items"].as_array().unwrap().len(), 0);

    let reply = get(
        &pool,
        &owner,
        &format!("/v1/alerts/low-stock?locationId={a}"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["location"]["name"], "A");
}

#[sqlx::test]
async fn low_stock_with_a_location_outside_the_scope_404s(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (_category, _item, a, _b, _c) = seeded(&pool, tenant).await;
    let _d = seed_scoped_location(&pool, tenant, "ext-d").await;
    let caller = owner.scoped_colleague(&["INVENTORY_VIEW"], &["ext-d"]);

    let reply = send(
        app(pool.clone()),
        call(
            "GET",
            &format!("/v1/alerts/low-stock?locationId={a}"),
            &caller,
            None,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
}

#[sqlx::test]
async fn low_stock_with_a_missing_location_404s(pool: PgPool) {
    let owner = owner();
    let missing = Uuid::now_v7();
    let reply = get(
        &pool,
        &owner,
        &format!("/v1/alerts/low-stock?locationId={missing}"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
}

#[sqlx::test]
async fn low_stock_without_view_permission_is_403(pool: PgPool) {
    let owner = owner();
    let nobody = owner.colleague(&[]);
    let reply = send(
        app(pool.clone()),
        call("GET", "/v1/alerts/low-stock", &nobody, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
    assert_eq!(reply.body["code"], "FORBIDDEN");
}

fn op_line(item: Uuid, quantity: &str, from: Option<Uuid>, to: Option<Uuid>) -> serde_json::Value {
    serde_json::json!({
        "itemId": item.to_string(),
        "quantity": quantity,
        "fromLocationId": from.map(|id| id.to_string()),
        "toLocationId": to.map(|id| id.to_string()),
    })
}

fn operation(kind: &str, lines: Vec<serde_json::Value>) -> serde_json::Value {
    serde_json::json!({ "type": kind, "lines": lines })
}

async fn post_operation(
    pool: &PgPool,
    caller: &crate::common::http::Caller,
    body: serde_json::Value,
) -> Reply {
    send(
        app(pool.clone()),
        call("POST", "/v1/operations", caller, Some(body)),
    )
    .await
}

async fn set_item_min_stock(pool: &PgPool, tenant: Uuid, item: Uuid, min_stock: i64) {
    sqlx::query("UPDATE items SET min_stock = $3 WHERE tenant_id = $1 AND id = $2")
        .bind(tenant)
        .bind(item)
        .bind(min_stock)
        .execute(pool)
        .await
        .unwrap();
}

async fn outbox_events(pool: &PgPool) -> Vec<(String, serde_json::Value)> {
    sqlx::query_as("SELECT type, payload FROM outbox_events ORDER BY created_at, id")
        .fetch_all(pool)
        .await
        .unwrap()
}

fn assert_location_event(
    payload: &serde_json::Value,
    item: Uuid,
    location: Uuid,
    quantity: &str,
    min_stock: &str,
) {
    assert_eq!(payload["threshold"], "LOCATION");
    assert_eq!(payload["itemId"], item.to_string());
    assert_eq!(payload["locationId"], location.to_string());
    assert_eq!(payload["quantity"], quantity);
    assert_eq!(payload["minStock"], min_stock);
}

#[sqlx::test]
async fn a_location_threshold_crossing_emits_one_location_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("ISSUE", vec![op_line(item, "4", Some(a), None)]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    let events = outbox_events(&pool).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "LOW_STOCK_CROSSED");
    assert_location_event(&events[0].1, item, a, "1.000", "2.000");
}

#[sqlx::test]
async fn a_item_total_threshold_crossing_emits_one_item_total_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 6, None).await;
    set_item_min_stock(&pool, tenant, item, 5).await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("ISSUE", vec![op_line(item, "2", Some(a), None)]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    let events = outbox_events(&pool).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "LOW_STOCK_CROSSED");
    assert_eq!(events[0].1["threshold"], "ITEM_TOTAL");
    assert_eq!(events[0].1["itemId"], item.to_string());
    assert_eq!(events[0].1["quantity"], "4.000");
    assert_eq!(events[0].1["minStock"], "5.000");
}

#[sqlx::test]
async fn a_crossing_of_location_and_item_total_emits_two_events(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;
    set_item_min_stock(&pool, tenant, item, 3).await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("ISSUE", vec![op_line(item, "4", Some(a), None)]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    let events = outbox_events(&pool).await;
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0].1["threshold"], "LOCATION");
    assert_eq!(events[0].1["quantity"], "1.000");
    assert_eq!(events[0].1["minStock"], "2.000");
    assert_eq!(events[1].1["threshold"], "ITEM_TOTAL");
    assert_eq!(events[1].1["quantity"], "1.000");
    assert_eq!(events[1].1["minStock"], "3.000");
}

#[sqlx::test]
async fn a_decrement_already_below_the_threshold_emits_no_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 1, Some(2)).await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("ISSUE", vec![op_line(item, "1", Some(a), None)]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    assert!(outbox_events(&pool).await.is_empty());
}

#[sqlx::test]
async fn a_receipt_emits_no_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("RECEIPT", vec![op_line(item, "3", None, Some(a))]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    assert!(outbox_events(&pool).await.is_empty());
}

#[sqlx::test]
async fn a_transfer_emits_no_item_total_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;
    let b = seed_location(&pool, tenant, "B").await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("TRANSFER", vec![op_line(item, "1", Some(a), Some(b))]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    assert!(outbox_events(&pool).await.is_empty());
}

#[sqlx::test]
async fn a_transfer_crosses_only_the_source_location_threshold(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;
    let b = seed_location(&pool, tenant, "B").await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("TRANSFER", vec![op_line(item, "4", Some(a), Some(b))]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    let events = outbox_events(&pool).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "LOW_STOCK_CROSSED");
    assert_location_event(&events[0].1, item, a, "1.000", "2.000");
}

#[sqlx::test]
async fn item_min_stock_zero_no_item_total_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 6, None).await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("ISSUE", vec![op_line(item, "2", Some(a), None)]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);

    assert!(outbox_events(&pool).await.is_empty());
}

#[sqlx::test]
async fn an_insufficient_stock_operation_emits_no_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;

    let reply = post_operation(
        &pool,
        &owner,
        operation("ISSUE", vec![op_line(item, "6", Some(a), None)]),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
    assert_eq!(reply.body["code"], "INSUFFICIENT_STOCK");

    assert!(outbox_events(&pool).await.is_empty());
}

#[sqlx::test]
async fn a_replayed_operation_emits_the_event_once(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;
    let body = operation("ISSUE", vec![op_line(item, "4", Some(a), None)]);
    let send_once = || {
        send(
            app(pool.clone()),
            call_with_headers(
                "POST",
                "/v1/operations",
                &owner,
                Some(body.clone()),
                &[("Idempotency-Key", "alert-key")],
            ),
        )
    };
    let first = send_once().await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);
    let second = send_once().await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(outbox_events(&pool).await.len(), 1);
}

#[sqlx::test]
async fn a_count_post_crossing_emits_a_location_event(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (item, a) = seed_stock(&pool, tenant, 5, Some(2)).await;

    let reply = send(
        app(pool.clone()),
        call(
            "POST",
            "/v1/counts",
            &owner,
            Some(serde_json::json!({ "locationId": a.to_string() })),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let id = reply.body["data"]["id"]
        .as_str()
        .expect("the count id")
        .parse::<Uuid>()
        .unwrap();

    let reply = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/counts/{id}/lines"),
            &owner,
            Some(
                serde_json::json!({ "lines": [{ "itemId": item.to_string(), "countedQty": "1" }] }),
            ),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let reply = send(
        app(pool.clone()),
        call(
            "POST",
            &format!("/v1/counts/{id}/post"),
            &owner,
            Some(serde_json::json!({})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let events = outbox_events(&pool).await;
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "LOW_STOCK_CROSSED");
    assert_eq!(events[0].1["threshold"], "LOCATION");
    assert_eq!(events[0].1["quantity"], "1.000");
    assert_eq!(events[0].1["minStock"], "2.000");
}

#[sqlx::test]
async fn low_stock_excludes_deleted_locations_and_items(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (category, _item, _a, b, _c) = seeded(&pool, tenant).await;
    let other = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-700",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    seed_level(&pool, tenant, other, b, 1, Some(2)).await;

    sqlx::query("UPDATE locations SET deleted_at = now() WHERE tenant_id = $1 AND id = $2")
        .bind(tenant)
        .bind(b)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE items SET deleted_at = now() WHERE tenant_id = $1 AND id = $2")
        .bind(tenant)
        .bind(other)
        .execute(&pool)
        .await
        .unwrap();

    let reply = get(&pool, &owner, "/v1/alerts/low-stock").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["location"]["name"], "A");
}

#[sqlx::test]
async fn low_stock_pages_and_orders(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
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
    let mut locations = Vec::new();
    for name in ["A", "B", "C"] {
        locations.push(seed_location(&pool, tenant, name).await);
    }
    seed_level(&pool, tenant, item, locations[0], 1, Some(2)).await;
    seed_level(&pool, tenant, item, locations[1], 0, Some(1)).await;
    seed_level(&pool, tenant, item, locations[2], 2, Some(2)).await;

    let reply = get(&pool, &owner, "/v1/alerts/low-stock?limit=2").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["location"]["name"], "A");
    assert_eq!(items[1]["location"]["name"], "B");
    assert_eq!(reply.body["data"]["pagination"]["total"], 3);
    assert_eq!(reply.body["data"]["pagination"]["totalPages"], 2);
}
