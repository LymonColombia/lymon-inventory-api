//! Tests for the stock templates: list, create and apply.

use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Caller, Reply, app, call_with_headers, owner, seed_category, seed_item, seed_location, send,
};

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

async fn post(pool: &PgPool, uri: &str, caller: &Caller, body: Value) -> Reply {
    send(app(pool.clone()), request(caller, "POST", uri, Some(body))).await
}

async fn set_level(
    pool: &PgPool,
    tenant: Uuid,
    item: Uuid,
    location: Uuid,
    quantity: i64,
    min_stock: Option<i64>,
    target: Option<i64>,
) {
    sqlx::query(
        "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity, min_stock, target_quantity)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(tenant)
    .bind(item)
    .bind(location)
    .bind(quantity)
    .bind(min_stock.map(rust_decimal::Decimal::from))
    .bind(target.map(rust_decimal::Decimal::from))
    .execute(pool)
    .await
    .unwrap();
}

async fn create_template(
    pool: &PgPool,
    owner: &Caller,
    _tenant: Uuid,
    name: &str,
    item: Uuid,
    target: &str,
) -> Value {
    let reply = post(
        pool,
        "/v1/stock-templates",
        owner,
        json!({"name": name, "items": [{"itemId": item.to_string(), "targetQuantity": target}]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["data"].clone()
}

#[sqlx::test]
async fn stock_templates_list_and_create(pool: PgPool) {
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

    let template = create_template(&pool, &owner, tenant, "Kit", item, "4").await;
    assert_eq!(template["name"], "Kit");
    assert_eq!(template["items"][0]["targetQuantity"], "4");

    let reply = get(&pool, "/v1/stock-templates", &owner).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let templates = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(templates.len(), 1);
    assert_eq!(templates[0]["name"], "Kit");
}

#[sqlx::test]
async fn stock_templates_create_rejects_an_empty_item_list(pool: PgPool) {
    let owner = owner();
    let reply = post(
        &pool,
        "/v1/stock-templates",
        &owner,
        json!({"name": "Kit", "items": []}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn stock_template_apply_copies_the_targets(pool: PgPool) {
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
    let template = create_template(&pool, &owner, tenant, "Kit", item, "5").await;
    let template_id = template["id"].as_str().unwrap().to_string();
    let location1 = seed_location(&pool, tenant, "Room 1").await;
    let location2 = seed_location(&pool, tenant, "Room 2").await;
    set_level(&pool, tenant, item, location1, 3, Some(2), None).await;

    let reply = post(
        &pool,
        &format!("/v1/stock-templates/{template_id}/apply"),
        &owner,
        json!({"locationIds": [location1.to_string(), location2.to_string()]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let levels = reply.body["data"].as_array().unwrap();
    assert_eq!(levels.len(), 2);
    for (index, location) in [location1, location2].iter().enumerate() {
        assert_eq!(levels[index]["location"]["id"], location.to_string());
        assert_eq!(
            levels[index]["quantity"],
            if *location == location1 { "3.000" } else { "0" }
        );
        assert_eq!(levels[index]["targetQuantity"], "5.000");
        if *location == location1 {
            assert_eq!(levels[index]["minStock"], "2.000");
        } else {
            assert!(levels[index]["minStock"].is_null());
        }
    }

    let (target1, min1, quantity1): (rust_decimal::Decimal, Option<rust_decimal::Decimal>, rust_decimal::Decimal) =
        sqlx::query_as(
            "SELECT target_quantity, min_stock, quantity FROM stock_levels WHERE item_id = $1 AND location_id = $2",
        )
        .bind(item)
        .bind(location1)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(target1, rust_decimal::Decimal::from(5));
    assert_eq!(min1, Some(rust_decimal::Decimal::from(2)));
    assert_eq!(quantity1, rust_decimal::Decimal::from(3));
}

#[sqlx::test]
async fn stock_template_names_are_unique_per_tenant_ignoring_case(pool: PgPool) {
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
    create_template(&pool, &owner, tenant, "Kit", item, "4").await;

    let reply = post(
        &pool,
        "/v1/stock-templates",
        &owner,
        json!({"name": " kit ", "items": [{"itemId": item.to_string(), "targetQuantity": "2"}]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
    assert_eq!(reply.body["code"], "STOCK_TEMPLATE_NAME_TAKEN");
}

#[sqlx::test]
async fn stock_template_create_rejects_an_unknown_item(pool: PgPool) {
    let owner = owner();
    let reply = post(
        &pool,
        "/v1/stock-templates",
        &owner,
        json!({
            "name": "Kit",
            "items": [{"itemId": Uuid::now_v7().to_string(), "targetQuantity": "2"}]
        }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
    assert_eq!(reply.body["details"]["line"], 0);
    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(audits, 0);
}

#[sqlx::test]
async fn stock_template_apply_requires_manage_in_reach(pool: PgPool) {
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
    let template = create_template(&pool, &owner, tenant, "Kit", item, "4").await;
    let template_id = template["id"].as_str().unwrap();
    let location = seed_location(&pool, tenant, "Room").await;
    let uri = format!("/v1/stock-templates/{template_id}/apply");
    let body = json!({"locationIds": [location.to_string()]});

    let viewer = owner.colleague(&["INVENTORY_VIEW"]);
    let reply = post(&pool, &uri, &viewer, body.clone()).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);

    let scoped = owner.scoped_colleague(&["INVENTORY_MANAGE"], &["p1"]);
    let reply = post(&pool, &uri, &scoped, body).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
}

#[sqlx::test]
async fn stock_template_apply_rejects_missing_template_and_empty_locations(pool: PgPool) {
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
    let location = seed_location(&pool, tenant, "Room").await;
    let template = create_template(&pool, &owner, tenant, "Kit", item, "4").await;
    let template_id = template["id"].as_str().unwrap();

    let reply = post(
        &pool,
        &format!("/v1/stock-templates/{}/apply", Uuid::now_v7()),
        &owner,
        json!({"locationIds": [location.to_string()]}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "STOCK_TEMPLATE_NOT_FOUND");

    let reply = post(
        &pool,
        &format!("/v1/stock-templates/{template_id}/apply"),
        &owner,
        json!({"locationIds": []}),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn stock_template_create_and_apply_audit_only_changes(pool: PgPool) {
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
    let template = create_template(&pool, &owner, tenant, "Kit", item, "5").await;
    let template_id = template["id"].as_str().unwrap();

    let (action, entity, before, after): (String, String, Option<Value>, Option<Value>) =
        sqlx::query_as(
            "SELECT action, entity_type, before_value, after_value FROM audit_log
             WHERE action = 'STOCK_TEMPLATE_CREATED'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(entity, "STOCK_TEMPLATE");
    assert_eq!(action, "STOCK_TEMPLATE_CREATED");
    assert!(before.is_none());
    assert_eq!(after.unwrap()["name"], "Kit");

    let location = seed_location(&pool, tenant, "Room").await;
    set_level(&pool, tenant, item, location, 3, Some(2), None).await;
    let apply = |pool: &PgPool| {
        let uri = format!("/v1/stock-templates/{template_id}/apply");
        let body = json!({"locationIds": [location.to_string()]});
        let pool = pool.clone();
        let owner = owner.clone();
        async move { post(&pool, &uri, &owner, body).await }
    };

    let reply = apply(&pool).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'STOCK_LEVEL_TARGETS_SET'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audits, 1);
    let (entity, entity_id): (String, Uuid) = sqlx::query_as(
        "SELECT entity_type, entity_id FROM audit_log WHERE action = 'STOCK_LEVEL_TARGETS_SET'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(entity, "STOCK_LEVEL");
    assert_eq!(entity_id, location);

    let reply = apply(&pool).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'STOCK_LEVEL_TARGETS_SET'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audits, 1);
}
