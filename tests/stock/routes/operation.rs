//! Tests for `POST /v1/operations`, the operation reads and the movements.

use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Caller, Reply, SERVICE_KEY, app, app_with_service_key, call_with_headers, owner, seed_category,
    seed_item, seed_level, seed_location, seed_scoped_location, send, service_call,
};

// ---------------------------------------------------------------- helpers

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

async fn post(pool: &PgPool, caller: &Caller, body: Value, key: Option<&str>) -> Reply {
    send(
        app(pool.clone()),
        request(caller, "POST", "/v1/operations", Some(body), key),
    )
    .await
}

async fn get(pool: &PgPool, uri: &str, caller: &Caller) -> Reply {
    send(app(pool.clone()), request(caller, "GET", uri, None, None)).await
}

/// A service-key POST to `/v1/operations`, acting for `tenant`.
async fn service_post(pool: &PgPool, tenant: Uuid, body: Value) -> Reply {
    send(
        app_with_service_key(pool.clone()),
        service_call("POST", "/v1/operations", SERVICE_KEY, tenant, Some(body)),
    )
    .await
}

fn line(item: Uuid, quantity: &str, from: Option<Uuid>, to: Option<Uuid>) -> Value {
    json!({
        "itemId": item.to_string(),
        "quantity": quantity,
        "fromLocationId": from.map(|id| id.to_string()),
        "toLocationId": to.map(|id| id.to_string()),
    })
}

async fn quantity_at(pool: &PgPool, item: Uuid, location: Uuid) -> rust_decimal::Decimal {
    sqlx::query_scalar("SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $2")
        .bind(item)
        .bind(location)
        .fetch_one(pool)
        .await
        .unwrap()
}

// ---------------------------------------------------------------- tests

#[sqlx::test]
async fn receipt_then_transfer_sets_balances_and_records_movements(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
    let b = seed_location(&pool, tenant, "B").await;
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
    seed_level(&pool, tenant, item, a, 5).await;

    // A receipt: 3 to B.
    let receipt = post(
        &pool,
        &owner,
        json!({"type": "RECEIPT", "lines": [line(item, "3", None, Some(b))]}),
        Some("r1"),
    )
    .await;
    assert_eq!(receipt.status, StatusCode::CREATED, "{}", receipt.body);

    // A transfer: 2 from A to B.
    let transfer = post(
        &pool,
        &owner,
        json!({"type": "TRANSFER", "lines": [line(item, "2", Some(a), Some(b))]}),
        None,
    )
    .await;
    assert_eq!(transfer.status, StatusCode::CREATED, "{}", transfer.body);

    // The balances of the transfer: A has 5 - 2 = 3, B has 3 + 2 = 5.
    let balances = transfer.body["data"]["balances"].as_array().unwrap();
    assert_eq!(balances.len(), 2);
    for balance in balances {
        if balance["locationId"] == json!(a.to_string()) {
            assert_eq!(balance["quantity"], "3.000");
        }
        if balance["locationId"] == json!(b.to_string()) {
            assert_eq!(balance["quantity"], "5.000");
        }
    }

    // The stock levels: A 3, B 5.
    assert_eq!(
        quantity_at(&pool, item, a).await,
        rust_decimal::Decimal::new(3000, 3)
    );
    assert_eq!(
        quantity_at(&pool, item, b).await,
        rust_decimal::Decimal::new(5000, 3)
    );

    // Two movements: the receipt into B, and the transfer (origin and
    // destination on one row).
    let movements: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_movements")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(movements, 2);

    // The operations list shows both, with their lines and without balances.
    let reply = get(&pool, "/v1/operations", &owner).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let listed = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(listed.len(), 2);
    for operation in listed {
        assert!(operation.get("balances").is_none());
        assert!(!operation["lines"].as_array().unwrap().is_empty());
    }
}

#[sqlx::test]
async fn insufficient_line_rolls_back_the_whole_operation(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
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
    seed_level(&pool, tenant, item, a, 2).await;

    // One line takes 1, the next wants 5: not enough left.
    let reply = post(
        &pool,
        &owner,
        json!({"type": "ISSUE", "lines": [line(item, "1", Some(a), None), line(item, "5", Some(a), None)]}),
        Some("k1"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
    assert_eq!(reply.body["code"], "INSUFFICIENT_STOCK");
    assert_eq!(reply.body["details"]["line"], 1);

    // Nothing was written: no operation, no movement, stock unchanged.
    let operations: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_operations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(operations, 0);
    let movements: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_movements")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(movements, 0);
    assert_eq!(
        quantity_at(&pool, item, a).await,
        rust_decimal::Decimal::new(2000, 3)
    );
}

#[sqlx::test]
async fn the_same_idempotency_key_returns_the_first_operation(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
    let b = seed_location(&pool, tenant, "B").await;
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
    seed_level(&pool, tenant, item, a, 5).await;

    let body = json!({"type": "TRANSFER", "lines": [line(item, "2", Some(a), Some(b))]}).clone();
    let first = post(&pool, &owner, body.clone(), Some("key-1")).await;
    assert_eq!(first.status, StatusCode::CREATED, "{}", first.body);

    let second = post(&pool, &owner, body, Some("key-1")).await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);
    assert_eq!(second.body["data"]["id"], first.body["data"]["id"]);
    assert_eq!(
        second.body["data"]["balances"],
        first.body["data"]["balances"]
    );
    assert_eq!(second.body["data"]["lines"], first.body["data"]["lines"]);

    // The stock moved once.
    assert_eq!(
        quantity_at(&pool, item, a).await,
        rust_decimal::Decimal::new(3000, 3)
    );

    let operations: i64 =
        sqlx::query_scalar("SELECT count(*) FROM stock_operations WHERE idempotency_key = 'key-1'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(operations, 1);
    let movements: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_movements")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(movements, 1);
}

#[sqlx::test]
async fn a_sale_snapshots_the_unit_price_of_the_item(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        true,
        Some("3500.00"),
    )
    .await;
    seed_level(&pool, tenant, item, a, 5).await;

    // A sale of 2, from A.
    let reply = post(
        &pool,
        &owner,
        json!({"type": "SALE", "lines": [line(item, "2", Some(a), None)]}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let line = &reply.body["data"]["lines"][0];
    assert_eq!(line["unitPrice"], json!("3500.00"));

    // The movement row carries the price too.
    let price: Option<String> =
        sqlx::query_scalar("SELECT unit_price::text FROM stock_movements WHERE type = 'SALE'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(price.as_deref(), Some("3500.00"));
}

#[sqlx::test]
async fn a_scoped_user_cannot_post_out_of_reach_and_only_sees_their_own(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
    let p1 = seed_scoped_location(&pool, tenant, "p1").await;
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
    seed_level(&pool, tenant, item, a, 5).await;

    // The owner posts an issue at A and a receipt at p1.
    let issue = post(
        &pool,
        &owner,
        json!({"type": "ISSUE", "lines": [line(item, "1", Some(a), None)]}),
        Some("s1"),
    )
    .await;
    assert_eq!(issue.status, StatusCode::CREATED, "{}", issue.body);
    let issue_id = issue.body["data"]["id"].as_str().unwrap().to_string();
    let receipt = post(
        &pool,
        &owner,
        json!({"type": "RECEIPT", "lines": [line(item, "1", None, Some(p1))]}),
        Some("s2"),
    )
    .await;
    assert_eq!(receipt.status, StatusCode::CREATED, "{}", receipt.body);

    // A scoped colleague reaches only p1.
    let scoped = owner.scoped_colleague(&["INVENTORY_MOVEMENT_CREATE", "INVENTORY_VIEW"], &["p1"]);

    // The scoped user cannot post to A.
    let reply = post(
        &pool,
        &scoped,
        json!({"type": "ISSUE", "lines": [line(item, "1", Some(a), None)]}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");

    // The scoped user only sees the operation that touches p1.
    let reply = get(&pool, "/v1/operations", &scoped).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], json!(receipt.body["data"]["id"]));

    // ... and by id: the issue at A is not found.
    let reply = get(&pool, &format!("/v1/operations/{issue_id}"), &scoped).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "OPERATION_NOT_FOUND");

    // Reusing the owner's key must not reveal the operation at A either.
    let reply = post(
        &pool,
        &scoped,
        json!({"type": "ISSUE", "lines": [line(item, "1", Some(a), None)]}),
        Some("s1"),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
    assert_eq!(
        quantity_at(&pool, item, a).await,
        rust_decimal::Decimal::new(4000, 3)
    );

    // The receipt at p1 is found, without balances.
    let uri = format!(
        "/v1/operations/{}",
        receipt.body["data"]["id"].as_str().unwrap()
    );
    let reply = get(&pool, &uri, &scoped).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(reply.body["data"].get("balances").is_none());

    // The movement reads are scoped the same way: only the receipt at p1.
    let reply = get(&pool, "/v1/movements", &scoped).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["toLocationId"], json!(p1.to_string()));
    assert_eq!(items[0]["operationId"], receipt.body["data"]["id"]);
}

#[sqlx::test]
async fn a_view_only_user_gets_403_on_posting(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
    let b = seed_location(&pool, tenant, "B").await;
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
    seed_level(&pool, tenant, item, a, 5).await;

    let viewer = owner.colleague(&["INVENTORY_VIEW"]);
    let reply = post(
        &pool,
        &viewer,
        json!({"type": "RECEIPT", "lines": [line(item, "1", None, Some(b))]}),
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
}

#[sqlx::test]
async fn the_service_key_may_only_post_sales(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
    let b = seed_location(&pool, tenant, "B").await;
    let item = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        true,
        Some("3500.00"),
    )
    .await;
    seed_level(&pool, tenant, item, a, 5).await;

    // A service key may only post SALE operations.
    let receipt = service_post(
        &pool,
        tenant,
        json!({"type": "RECEIPT", "lines": [line(item, "1", None, Some(b))]}),
    )
    .await;
    assert_eq!(receipt.status, StatusCode::FORBIDDEN, "{}", receipt.body);

    // A service key may post a SALE.
    let sale = service_post(
        &pool,
        tenant,
        json!({"type": "SALE", "lines": [line(item, "1", Some(a), None)]}),
    )
    .await;
    assert_eq!(sale.status, StatusCode::CREATED, "{}", sale.body);
}

#[sqlx::test]
async fn fifty_parallel_out_operations_never_go_negative(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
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
    seed_level(&pool, tenant, item, a, 10).await;

    // A 60-connection pool so all 50 requests can run at once.
    let options = pool.connect_options();
    let big_pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(60)
        .connect_with(options.as_ref().clone())
        .await
        .unwrap();

    let app = app(big_pool.clone());
    let mut set = tokio::task::JoinSet::new();
    for i in 0..50 {
        let router = app.clone();
        let owner = owner.clone();
        let item = item.to_string();
        let a = a.to_string();
        let key = format!("k{i}");
        set.spawn(async move {
            let line_value = line(item.parse().unwrap(), "1", Some(a.parse().unwrap()), None);
            let body = json!({"type": "ISSUE", "lines": [line_value]});
            let reply = send(
                router,
                request(&owner, "POST", "/v1/operations", Some(body), Some(&key)),
            )
            .await;
            (reply.status, reply.body)
        });
    }
    let mut created = 0;
    let mut conflicts = 0;
    while let Some(out) = set.join_next().await {
        let (status, body) = out.unwrap();
        if status == StatusCode::CREATED {
            created += 1;
        } else {
            conflicts += 1;
            assert_eq!(status, StatusCode::CONFLICT, "{}", body);
            assert_eq!(body["code"], "INSUFFICIENT_STOCK", "{}", body);
        }
    }
    assert_eq!(created, 10, "created={created}");
    assert_eq!(conflicts, 40, "conflicts={conflicts}");
    assert_eq!(
        quantity_at(&pool, item, a).await,
        rust_decimal::Decimal::new(0, 3)
    );
    let operations: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_operations")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(operations, 10);
}
