//! Tests for the movement reads: filters and the joined operation type.

use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Caller, Reply, app, call_with_headers, owner, seed_category, seed_item, seed_level,
    seed_location, send,
};

// ---------------------------------------------------------------- helpers

fn request(
    caller: &Caller,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> Request<axum::body::Body> {
    call_with_headers(method, uri, caller, body, &[])
}

async fn get(pool: &PgPool, uri: &str, caller: &Caller) -> Reply {
    send(app(pool.clone()), request(caller, "GET", uri, None)).await
}

fn line(item: Uuid, quantity: &str, from: Option<Uuid>, to: Option<Uuid>) -> Value {
    json!({
        "itemId": item.to_string(),
        "quantity": quantity,
        "fromLocationId": from.map(|id| id.to_string()),
        "toLocationId": to.map(|id| id.to_string()),
    })
}

// ---------------------------------------------------------------- tests

#[sqlx::test]
async fn movement_reads_filter_by_item_location_type_and_date(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let a = seed_location(&pool, tenant, "A").await;
    let b = seed_location(&pool, tenant, "B").await;
    let item1 = seed_item(
        &pool,
        tenant,
        category,
        "AGUA-600",
        "CONSUMABLE",
        false,
        None,
    )
    .await;
    let item2 = seed_item(
        &pool,
        tenant,
        category,
        "ACITAMBO",
        "CONSUMABLE",
        true,
        Some("3500.00"),
    )
    .await;
    seed_level(&pool, tenant, item1, a, 5).await;
    seed_level(&pool, tenant, item2, a, 5).await;

    // A transfer of 2 of item1 from A to B, and a sale of 1 of item2 from A.
    let transfer = send(
        app(pool.clone()),
        request(
            &owner,
            "POST",
            "/v1/operations",
            Some(json!({"type": "TRANSFER", "lines": [line(item1, "2", Some(a), Some(b))]})),
        ),
    )
    .await;
    assert_eq!(transfer.status, StatusCode::CREATED, "{}", transfer.body);
    let sale = send(
        app(pool.clone()),
        request(
            &owner,
            "POST",
            "/v1/operations",
            Some(json!({"type": "SALE", "lines": [line(item2, "1", Some(a), None)]})),
        ),
    )
    .await;
    assert_eq!(sale.status, StatusCode::CREATED, "{}", sale.body);

    // All movements: one for the transfer, one for the sale.
    let reply = get(&pool, "/v1/movements", &owner).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["data"]["items"].as_array().unwrap().len(), 2);

    // Filter by item.
    let uri = format!("/v1/movements?itemId={}", item1);
    let reply = get(&pool, &uri, &owner).await;
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["type"], "TRANSFER");
    for item in items {
        assert_eq!(item["itemId"], json!(item1.to_string()));
    }

    // Filter by location: the movements that touch A.
    let uri = format!("/v1/movements?locationId={}", a);
    let reply = get(&pool, &uri, &owner).await;
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);

    // Filter by type: only the sale.
    let uri = "/v1/movements?type=SALE";
    let reply = get(&pool, uri, &owner).await;
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["type"], "SALE");

    // The date filters exclude everything.
    let uri = "/v1/movements?from=2030-01-01T00:00:00Z";
    let reply = get(&pool, uri, &owner).await;
    assert_eq!(reply.body["data"]["items"].as_array().unwrap().len(), 0);
    let uri = "/v1/movements?to=1970-01-01T00:00:00Z";
    let reply = get(&pool, uri, &owner).await;
    assert_eq!(reply.body["data"]["items"].as_array().unwrap().len(), 0);
}
