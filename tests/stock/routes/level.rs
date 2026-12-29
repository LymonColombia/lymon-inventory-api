use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Caller, app, call, insert_item, owner, seed_category, seed_item, seed_level, seed_location,
    send,
};

async fn put_hotel(pool: &PgPool, owner: &Caller, hotel: &str) -> Uuid {
    let reply = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/locations/by-ref/lyhost/hotel/{hotel}"),
            owner,
            Some(json!({"kind": "SITE", "name": format!("Hotel {hotel}")})),
        ),
    )
    .await;
    reply.body["data"]["id"].as_str().unwrap().parse().unwrap()
}

#[sqlx::test]
async fn item_stock_shows_only_locations_in_reach(pool: PgPool) {
    let owner = owner();
    let h1 = put_hotel(&pool, &owner, "h1").await;
    let h2 = put_hotel(&pool, &owner, "h2").await;
    let category = send(
        app(pool.clone()),
        call(
            "POST",
            "/v1/categories",
            &owner,
            Some(json!({"name": "Minibar"})),
        ),
    )
    .await
    .body["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let item = insert_item(&pool, owner.tenant, &category, None).await;
    for (location, quantity) in [(h1, 3), (h2, 5)] {
        sqlx::query(
            "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity, target_quantity)
             VALUES ($1, $2, $3, $4, 4)",
        )
        .bind(owner.tenant)
        .bind(item)
        .bind(location)
        .bind(quantity)
        .execute(&pool)
        .await
        .unwrap();
    }
    let uri = format!("/v1/items/{item}/stock");

    let reply = send(app(pool.clone()), call("GET", &uri, &owner, None)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let levels = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(levels.len(), 2);
    assert_eq!(levels[0]["location"]["name"], "Hotel h1");
    assert_eq!(levels[0]["item"]["name"], "Agua");
    assert_eq!(levels[0]["shortage"], "1.000");

    let staff = owner.scoped_colleague(&["INVENTORY_VIEW"], &["h2"]);
    let reply = send(app(pool.clone()), call("GET", &uri, &staff, None)).await;
    let levels = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(levels.len(), 1);
    assert_eq!(levels[0]["location"]["name"], "Hotel h2");

    let reply = send(
        app(pool),
        call(
            "GET",
            &format!("/v1/items/{}/stock", Uuid::now_v7()),
            &owner,
            None,
        ),
    )
    .await;
    assert_eq!(reply.body["code"], "ITEM_NOT_FOUND");
}

async fn level_at(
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

#[sqlx::test]
async fn location_stock_lists_the_location_without_descendants(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room 1").await;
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
    level_at(&pool, tenant, item, location, 3, Some(5)).await;

    let reply = send(
        app(pool.clone()),
        call(
            "GET",
            &format!("/v1/locations/{location}/stock"),
            &owner,
            None,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let levels = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(levels.len(), 1);
    assert_eq!(levels[0]["item"]["name"], "AGUA-600");
    assert_eq!(levels[0]["location"]["name"], "Room 1");
    assert_eq!(levels[0]["quantity"], "3.000");
    assert_eq!(levels[0]["targetQuantity"], "5.000");
    assert_eq!(levels[0]["shortage"], "2.000");
}

#[sqlx::test]
async fn location_stock_with_descendants_sums_the_subtree(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let parent = seed_location(&pool, tenant, "Hotel").await;
    let child = seed_location(&pool, tenant, "Room").await;
    sqlx::query("UPDATE locations SET parent_id = $1 WHERE id = $2")
        .bind(parent)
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
    level_at(&pool, tenant, item, parent, 2, None).await;
    level_at(&pool, tenant, item, child, 3, None).await;

    let reply = send(
        app(pool.clone()),
        call(
            "GET",
            &format!("/v1/locations/{parent}/stock?includeDescendants=true"),
            &owner,
            None,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let levels = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(levels.len(), 1);
    assert_eq!(levels[0]["quantity"], "5.000");
    assert!(levels[0]["targetQuantity"].is_null());
    assert_eq!(levels[0]["location"]["name"], "Hotel");
}

#[sqlx::test]
async fn location_stock_outside_reach_answers_404(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room").await;
    let other = seed_location(&pool, tenant, "Other").await;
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
    level_at(&pool, tenant, item, location, 1, None).await;

    let staff = owner.scoped_colleague(&["INVENTORY_VIEW"], &[]);
    let reply = send(
        app(pool.clone()),
        call("GET", &format!("/v1/locations/{other}/stock"), &staff, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
}

fn target_line(item: Uuid, target: Option<&str>, min: Option<&str>) -> serde_json::Value {
    json!({
        "itemId": item.to_string(),
        "targetQuantity": target,
        "minStock": min,
    })
}

#[sqlx::test]
async fn set_targets_sets_the_thresholds(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room").await;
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
    seed_level(&pool, tenant, item, location, 3).await;

    let reply = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/locations/{location}/targets"),
            &owner,
            Some(json!({"lines": [target_line(item, Some("5"), None)]})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let levels = reply.body["data"].as_array().unwrap();
    assert_eq!(levels.len(), 1);
    assert_eq!(levels[0]["targetQuantity"], "5.000");
    assert_eq!(levels[0]["quantity"], "3.000");
    assert!(levels[0]["minStock"].is_null());
}

#[sqlx::test]
async fn set_targets_rejects_a_repeated_item(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room").await;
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

    let reply = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/locations/{location}/targets"),
            &owner,
            Some(json!({"lines": [target_line(item, None, None), target_line(item, None, None)]})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn set_targets_rejects_an_unknown_item(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let location = seed_location(&pool, tenant, "Room").await;
    let unknown = Uuid::now_v7();

    let reply = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/locations/{location}/targets"),
            &owner,
            Some(json!({"lines": [target_line(unknown, Some("5"), None)]})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn set_targets_clears_thresholds(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room").await;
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
    seed_level(&pool, tenant, item, location, 2).await;

    let put = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/locations/{location}/targets"),
            &owner,
            Some(json!({"lines": [target_line(item, Some("5"), Some("1"))]})),
        ),
    )
    .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.body);

    let reply = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/locations/{location}/targets"),
            &owner,
            Some(json!({"lines": [target_line(item, None, None)]})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let levels = reply.body["data"].as_array().unwrap();
    assert_eq!(levels[0]["targetQuantity"], Value::Null);
    assert_eq!(levels[0]["minStock"], Value::Null);
}

#[sqlx::test]
async fn location_stock_with_descendants_sums_targets_and_clears_min_stock(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let parent = seed_location(&pool, tenant, "Hotel").await;
    let child = seed_location(&pool, tenant, "Room").await;
    sqlx::query("UPDATE locations SET parent_id = $1 WHERE id = $2")
        .bind(parent)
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
    level_at(&pool, tenant, item, parent, 2, Some(4)).await;
    level_at(&pool, tenant, item, child, 3, Some(5)).await;
    sqlx::query("UPDATE stock_levels SET min_stock = 1 WHERE item_id = $1 AND location_id = $2")
        .bind(item)
        .bind(child)
        .execute(&pool)
        .await
        .unwrap();

    let reply = send(
        app(pool.clone()),
        call(
            "GET",
            &format!("/v1/locations/{parent}/stock?includeDescendants=true"),
            &owner,
            None,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let levels = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(levels.len(), 1);
    assert_eq!(levels[0]["quantity"], "5.000");
    assert_eq!(levels[0]["targetQuantity"], "9.000");
    assert!(levels[0]["minStock"].is_null());
    assert_eq!(levels[0]["shortage"], "4.000");
}

#[sqlx::test]
async fn set_targets_creates_a_level_with_zero_quantity_and_audits_it(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room").await;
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

    let reply = send(
        app(pool.clone()),
        call(
            "PUT",
            &format!("/v1/locations/{location}/targets"),
            &owner,
            Some(json!({"lines": [target_line(item, Some("5"), Some("2"))]})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let (quantity, min_stock, target): (
        rust_decimal::Decimal,
        Option<rust_decimal::Decimal>,
        Option<rust_decimal::Decimal>,
    ) = sqlx::query_as(
        "SELECT quantity, min_stock, target_quantity FROM stock_levels
         WHERE item_id = $1 AND location_id = $2",
    )
    .bind(item)
    .bind(location)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(quantity, rust_decimal::Decimal::ZERO);
    assert_eq!(min_stock, Some(rust_decimal::Decimal::from(2)));
    assert_eq!(target, Some(rust_decimal::Decimal::from(5)));

    let (action, entity, entity_id, before, after): (
        String,
        String,
        Uuid,
        Option<Value>,
        Option<Value>,
    ) = sqlx::query_as(
        "SELECT action, entity_type, entity_id, before_value, after_value FROM audit_log",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(action, "STOCK_LEVEL_TARGETS_SET");
    assert_eq!(entity, "STOCK_LEVEL");
    assert_eq!(entity_id, location);
    assert!(before.is_none());
    let after = after.unwrap();
    assert_eq!(after["item"]["id"], item.to_string());
    assert_eq!(after["targetQuantity"], "5.000");
    assert_eq!(after["minStock"], "2.000");
}

#[sqlx::test]
async fn set_targets_skips_writes_and_audits_when_unchanged(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room").await;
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
    seed_level(&pool, tenant, item, location, 3).await;
    let uri = format!("/v1/locations/{location}/targets");

    let put = |body: Value| call("PUT", &uri, &owner, Some(body));
    let reply = send(
        app(pool.clone()),
        put(json!({"lines": [target_line(item, Some("5"), Some("2"))]})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let updated_at: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        "SELECT updated_at FROM stock_levels WHERE item_id = $1 AND location_id = $2",
    )
    .bind(item)
    .bind(location)
    .fetch_one(&pool)
    .await
    .unwrap();

    let reply = send(
        app(pool.clone()),
        put(json!({"lines": [target_line(item, Some("5"), Some("2"))]})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let unchanged_at: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        "SELECT updated_at FROM stock_levels WHERE item_id = $1 AND location_id = $2",
    )
    .bind(item)
    .bind(location)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(unchanged_at, updated_at);
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'STOCK_LEVEL_TARGETS_SET'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audits, 1);

    let reply = send(
        app(pool.clone()),
        put(json!({"lines": [target_line(item, Some("6"), Some("2"))]})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'STOCK_LEVEL_TARGETS_SET'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audits, 2);
    let (before, after): (Value, Value) = sqlx::query_as(
        "SELECT before_value, after_value FROM audit_log
         WHERE action = 'STOCK_LEVEL_TARGETS_SET' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_ne!(before["targetQuantity"], after["targetQuantity"]);
    assert!(before.get("quantity").is_none());
    assert!(after.get("quantity").is_none());
    assert!(before.get("minStock").is_none());
    assert!(after.get("minStock").is_none());
    // A location has many levels: the row still says which item changed.
    assert_eq!(before["item"]["id"], item.to_string());
    assert_eq!(after["item"]["id"], item.to_string());
}

#[sqlx::test]
async fn set_targets_validates_lines_and_checks_manage_in_reach(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let category = seed_category(&pool, tenant).await;
    let location = seed_location(&pool, tenant, "Room").await;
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
    let uri = format!("/v1/locations/{location}/targets");

    let empty = send(
        app(pool.clone()),
        call("PUT", &uri, &owner, Some(json!({"lines": []}))),
    )
    .await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST, "{}", empty.body);
    assert_eq!(empty.body["code"], "DOMAIN_RULE_VIOLATION");

    let negative = send(
        app(pool.clone()),
        call(
            "PUT",
            &uri,
            &owner,
            Some(json!({"lines": [target_line(item, Some("-1"), None)]})),
        ),
    )
    .await;
    assert_eq!(
        negative.status,
        StatusCode::BAD_REQUEST,
        "{}",
        negative.body
    );
    assert_eq!(negative.body["code"], "VALIDATION_ERROR");

    let body = json!({"lines": [target_line(item, Some("5"), None)]});
    let viewer = owner.colleague(&["INVENTORY_VIEW"]);
    let reply = send(
        app(pool.clone()),
        call("PUT", &uri, &viewer, Some(body.clone())),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);

    let scoped = owner.scoped_colleague(&["INVENTORY_MANAGE"], &["p1"]);
    let reply = send(app(pool.clone()), call("PUT", &uri, &scoped, Some(body))).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
}
