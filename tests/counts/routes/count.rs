use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Caller, Reply, SERVICE_KEY, app, app_with_service_key, call_with_headers, owner, seed_item,
    seed_level, seed_location, seed_scoped_location, send, service_call,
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

async fn put(pool: &PgPool, uri: &str, caller: &Caller, body: Value) -> Reply {
    send(app(pool.clone()), request(caller, "PUT", uri, Some(body))).await
}

fn open_body(location: Uuid) -> Value {
    json!({ "locationId": location.to_string() })
}

fn count_line(item: Uuid, counted: &str) -> Value {
    json!({ "itemId": item.to_string(), "countedQty": counted })
}

async fn room(pool: &PgPool, tenant: Uuid, name: &str) -> Uuid {
    seed_location(pool, tenant, name).await
}

async fn seeded_item(pool: &PgPool, tenant: Uuid, sku: &str) -> Uuid {
    let category_id = Uuid::now_v7();
    sqlx::query("INSERT INTO categories (id, tenant_id, name) VALUES ($1, $2, $3)")
        .bind(category_id)
        .bind(tenant)
        .bind(format!("Cat {category_id}"))
        .execute(pool)
        .await
        .unwrap();
    seed_item(pool, tenant, category_id, sku, "CONSUMABLE", false, None).await
}

async fn set_quantity(pool: &PgPool, tenant: Uuid, item: Uuid, location: Uuid, quantity: i64) {
    sqlx::query(
        "UPDATE stock_levels SET quantity = $4 WHERE tenant_id = $1 AND item_id = $2 AND location_id = $3",
    )
    .bind(tenant)
    .bind(item)
    .bind(location)
    .bind(quantity)
    .execute(pool)
    .await
    .unwrap();
}

fn count_id(reply: &Reply) -> Uuid {
    reply.body["data"]["id"]
        .as_str()
        .expect("the count id")
        .parse()
        .unwrap()
}

async fn stocked_room(pool: &PgPool, tenant: Uuid) -> (Uuid, Uuid) {
    let location = room(pool, tenant, "Room").await;
    let item = seeded_item(pool, tenant, "AGUA-600").await;
    seed_level(pool, tenant, item, location, 5).await;
    (location, item)
}

async fn open_count(pool: &PgPool, caller: &Caller, location: Uuid) -> Uuid {
    let reply = post(pool, "/v1/counts", caller, open_body(location)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    count_id(&reply)
}

async fn record_lines(
    pool: &PgPool,
    caller: &Caller,
    id: Uuid,
    item: Uuid,
    counted: &str,
) -> Reply {
    put(
        pool,
        &format!("/v1/counts/{id}/lines"),
        caller,
        json!({ "lines": [count_line(item, counted)] }),
    )
    .await
}

async fn post_count(pool: &PgPool, caller: &Caller, id: Uuid) -> Reply {
    post(pool, &format!("/v1/counts/{id}/post"), caller, json!({})).await
}

async fn cancel_count(pool: &PgPool, caller: &Caller, id: Uuid) -> Reply {
    post(pool, &format!("/v1/counts/{id}/cancel"), caller, json!({})).await
}

async fn get_count(pool: &PgPool, caller: &Caller, id: Uuid) -> Reply {
    get(pool, &format!("/v1/counts/{id}"), caller).await
}

#[sqlx::test]
async fn open_creates_an_open_count_with_the_positive_stock_snapshot_and_audits_it(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let location = room(&pool, tenant, "Room").await;
    let item = seeded_item(&pool, tenant, "AGUA-600").await;
    let other = seeded_item(&pool, tenant, "TISSU-500").await;
    seed_level(&pool, tenant, item, location, 5).await;
    seed_level(&pool, tenant, other, location, 0).await;

    let reply = post(&pool, "/v1/counts", &owner, open_body(location)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(reply.body["data"]["status"], "OPEN");
    let lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["itemId"], item.to_string());
    assert_eq!(lines[0]["expectedQty"], "5.000");
    assert!(lines[0]["countedQty"].is_null());
    assert!(lines[0]["difference"].is_null());

    let (action, entity, entity_id, before): (String, String, Uuid, Option<Value>) =
        sqlx::query_as("SELECT action, entity_type, entity_id, before_value FROM audit_log")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(action, "STOCK_COUNT_OPENED");
    assert_eq!(entity, "STOCK_COUNT");
    assert_eq!(entity_id, count_id(&reply));
    assert!(before.is_none());
}

#[sqlx::test]
async fn open_on_a_location_without_stock_gives_an_empty_lines(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let location = room(&pool, tenant, "Room").await;

    let reply = post(&pool, "/v1/counts", &owner, open_body(location)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(reply.body["data"]["lines"].as_array().unwrap().len(), 0);
}

#[sqlx::test]
async fn open_twice_on_one_location_conflicts_count_already_open(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let location = room(&pool, tenant, "Room").await;

    open_count(&pool, &owner, location).await;
    let second = post(&pool, "/v1/counts", &owner, open_body(location)).await;
    assert_eq!(second.status, StatusCode::CONFLICT, "{}", second.body);
    assert_eq!(second.body["code"], "COUNT_ALREADY_OPEN");
}

#[sqlx::test]
async fn open_with_a_missing_location_is_not_found(pool: PgPool) {
    let owner = owner();
    let missing = Uuid::now_v7();

    let reply = post(
        &pool,
        "/v1/counts",
        &owner,
        json!({ "locationId": missing.to_string() }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
}

#[sqlx::test]
async fn open_with_an_out_of_scope_location_is_not_found(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let scoped =
        owner.scoped_colleague(&["INVENTORY_VIEW", "INVENTORY_MOVEMENT_CREATE"], &["prop"]);
    seed_scoped_location(&pool, tenant, "prop").await;
    let location = room(&pool, tenant, "Room").await;

    let reply = post(&pool, "/v1/counts", &scoped, open_body(location)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");
}

#[sqlx::test]
async fn open_needs_the_move_permission(pool: PgPool) {
    let view_only = owner().colleague(&["INVENTORY_VIEW"]);
    let tenant = view_only.tenant;
    let location = room(&pool, tenant, "Room").await;

    let reply = post(&pool, "/v1/counts", &view_only, open_body(location)).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
}

#[sqlx::test]
async fn the_service_key_opens_a_count(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let location = room(&pool, tenant, "Room").await;

    let reply = send(
        app_with_service_key(pool.clone()),
        service_call(
            "POST",
            "/v1/counts",
            SERVICE_KEY,
            tenant,
            Some(open_body(location)),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    assert_eq!(reply.body["data"]["status"], "OPEN");
}

#[sqlx::test]
async fn list_filters_by_location_and_status_and_pages(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let first = room(&pool, tenant, "First").await;
    let second = room(&pool, tenant, "Second").await;
    let third = room(&pool, tenant, "Third").await;
    let item = seeded_item(&pool, tenant, "AGUA-600").await;
    seed_level(&pool, tenant, item, first, 5).await;

    let first_id = open_count(&pool, &owner, first).await;
    open_count(&pool, &owner, second).await;
    let third_id = open_count(&pool, &owner, third).await;
    let cancelled = cancel_count(&pool, &owner, third_id).await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);

    let at_first = get(&pool, &format!("/v1/counts?locationId={first}"), &owner).await;
    assert_eq!(at_first.status, StatusCode::OK, "{}", at_first.body);
    assert_eq!(at_first.body["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        at_first.body["data"]["items"][0]["id"],
        first_id.to_string()
    );

    let all = get(&pool, "/v1/counts", &owner).await;
    assert_eq!(all.status, StatusCode::OK, "{}", all.body);
    assert_eq!(all.body["data"]["items"].as_array().unwrap().len(), 3);

    let page_one = get(&pool, "/v1/counts?limit=1&page=1", &owner).await;
    let page_two = get(&pool, "/v1/counts?limit=1&page=2", &owner).await;
    assert_eq!(page_two.status, StatusCode::OK, "{}", page_two.body);
    assert_eq!(page_two.body["data"]["items"].as_array().unwrap().len(), 1);
    assert_eq!(page_two.body["data"]["pagination"]["total"], 3);
    assert_ne!(
        page_one.body["data"]["items"][0]["id"],
        page_two.body["data"]["items"][0]["id"]
    );

    let open = get(&pool, "/v1/counts?status=OPEN", &owner).await;
    assert_eq!(open.status, StatusCode::OK, "{}", open.body);
    let open_ids: Vec<&Value> = open.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|count| &count["id"])
        .collect();
    assert_eq!(open_ids.len(), 2);
    assert!(!open_ids.contains(&&json!(third_id.to_string())));
}

#[sqlx::test]
async fn list_is_scoped(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let scoped =
        owner.scoped_colleague(&["INVENTORY_VIEW", "INVENTORY_MOVEMENT_CREATE"], &["prop"]);
    let prop = seed_scoped_location(&pool, tenant, "prop").await;
    let other = room(&pool, tenant, "Other").await;

    let scoped_id = open_count(&pool, &scoped, prop).await;
    open_count(&pool, &owner, other).await;

    let reply = get(&pool, "/v1/counts", &scoped).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let ids = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(ids.len(), 1);
    assert_eq!(ids[0]["id"], scoped_id.to_string());
}

#[sqlx::test]
async fn get_returns_a_count_with_its_lines(pool: PgPool) {
    let owner = owner();
    let (location, item) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;

    let reply = get_count(&pool, &owner, id).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["data"]["id"], id.to_string());
    assert_eq!(reply.body["data"]["status"], "OPEN");
    let lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["itemId"], item.to_string());
    assert_eq!(lines[0]["expectedQty"], "5.000");
}

#[sqlx::test]
async fn get_with_a_missing_count_is_not_found(pool: PgPool) {
    let owner = owner();

    let reply = get_count(&pool, &owner, Uuid::now_v7()).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "COUNT_NOT_FOUND");
}

#[sqlx::test]
async fn get_with_an_out_of_scope_count_is_not_found(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let scoped = owner.scoped_colleague(&["INVENTORY_VIEW"], &["prop"]);
    seed_scoped_location(&pool, tenant, "prop").await;
    let other = room(&pool, tenant, "Other").await;

    let id = open_count(&pool, &owner, other).await;

    let reply = get_count(&pool, &scoped, id).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "COUNT_NOT_FOUND");
}

#[sqlx::test]
async fn record_lines_updates_expected_from_current_stock_and_audits_it(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (location, item) = stocked_room(&pool, tenant).await;
    let id = open_count(&pool, &owner, location).await;
    set_quantity(&pool, tenant, item, location, 3).await;

    let reply = record_lines(&pool, &owner, id, item, "2.000").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["itemId"], item.to_string());
    assert_eq!(lines[0]["expectedQty"], "3.000");
    assert_eq!(lines[0]["countedQty"], "2.000");
    assert_eq!(lines[0]["difference"], "-1.000");

    let (action, entity_id): (String, Uuid) = sqlx::query_as(
        "SELECT action, entity_id FROM audit_log
         WHERE action = 'STOCK_COUNT_LINES_RECORDED'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(action, "STOCK_COUNT_LINES_RECORDED");
    assert_eq!(entity_id, id);
}

#[sqlx::test]
async fn record_lines_adds_a_new_item_with_expected_zero(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (location, _) = stocked_room(&pool, tenant).await;
    let other = seeded_item(&pool, tenant, "TISSU-500").await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, other, "4.000").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let lines = reply.body["data"]["lines"].as_array().unwrap();
    assert_eq!(lines.len(), 2);
    let other_line = lines
        .iter()
        .find(|line| line["itemId"] == other.to_string())
        .unwrap();
    assert_eq!(other_line["expectedQty"], "0");
    assert_eq!(other_line["countedQty"], "4.000");
    assert_eq!(other_line["difference"], "4.000");
}

#[sqlx::test]
async fn record_lines_unchanged_writes_nothing_and_no_new_audit(pool: PgPool) {
    let owner = owner();
    let (location, item) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;

    let first = record_lines(&pool, &owner, id, item, "5.000").await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    // The same quantity, written another way.
    let second = record_lines(&pool, &owner, id, item, "5").await;
    assert_eq!(second.status, StatusCode::OK, "{}", second.body);

    let audits: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM audit_log WHERE action = 'STOCK_COUNT_LINES_RECORDED'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(audits, 1);
}

#[sqlx::test]
async fn record_lines_rejects_an_empty_request(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let id = open_count(&pool, &owner, location).await;

    let reply = put(
        &pool,
        &format!("/v1/counts/{id}/lines"),
        &owner,
        json!({ "lines": [] }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
    assert_eq!(reply.body["details"]["line"], 0);
}

#[sqlx::test]
async fn record_lines_rejects_a_repeated_item(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let item = seeded_item(&pool, owner.tenant, "AGUA-600").await;
    let id = open_count(&pool, &owner, location).await;

    let reply = put(
        &pool,
        &format!("/v1/counts/{id}/lines"),
        &owner,
        json!({ "lines": [count_line(item, "1.000"), count_line(item, "2.000")] }),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
    assert_eq!(reply.body["details"]["line"], 1);
}

#[sqlx::test]
async fn record_lines_rejects_an_unknown_item(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, Uuid::now_v7(), "1.000").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
    assert_eq!(reply.body["details"]["line"], 0);
}

#[sqlx::test]
async fn record_lines_rejects_a_negative_counted_qty(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let item = seeded_item(&pool, owner.tenant, "AGUA-600").await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, item, "-1.000").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "VALIDATION_ERROR");
}

#[sqlx::test]
async fn record_lines_rejects_a_counted_qty_with_too_many_decimals(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let item = seeded_item(&pool, owner.tenant, "AGUA-600").await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, item, "1.2345").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "VALIDATION_ERROR");
}

#[sqlx::test]
async fn record_lines_on_a_posted_count_is_a_rule_violation(pool: PgPool) {
    let owner = owner();
    let (location, item) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;

    let posted = post_count(&pool, &owner, id).await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);

    let reply = record_lines(&pool, &owner, id, item, "5.000").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn post_with_differences_creates_a_count_operation_updates_stock_and_returns_adjustments(
    pool: PgPool,
) {
    let owner = owner();
    let (location, item) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, item, "3.000").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let posted = post_count(&pool, &owner, id).await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    assert!(posted.body["data"]["operationId"].as_str().is_some());
    let adjustments = posted.body["data"]["adjustments"].as_array().unwrap();
    assert_eq!(adjustments.len(), 1);
    assert_eq!(adjustments[0]["item"]["id"], item.to_string());
    assert_eq!(adjustments[0]["item"]["name"], "AGUA-600");
    assert_eq!(adjustments[0]["delta"], "-2.000");

    let reply = get_count(&pool, &owner, id).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["data"]["status"], "POSTED");
    assert!(reply.body["data"]["postedAt"].is_string());

    let quantity: rust_decimal::Decimal = sqlx::query_scalar(
        "SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $2",
    )
    .bind(item)
    .bind(location)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(quantity, rust_decimal::Decimal::from(3));

    let (kind, reason, from): (String, Option<String>, Option<Uuid>) = sqlx::query_as(
        "SELECT m.type, m.reason, m.from_location_id
         FROM stock_movements m
         JOIN stock_operations o ON o.id = m.operation_id
         WHERE o.type = 'COUNT'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kind, "ADJUSTMENT");
    assert_eq!(reason.as_deref(), Some("count"));
    assert_eq!(from, Some(location));

    let (action, entity_id): (String, Uuid) = sqlx::query_as(
        "SELECT action, entity_id FROM audit_log WHERE action = 'STOCK_COUNT_POSTED'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(action, "STOCK_COUNT_POSTED");
    assert_eq!(entity_id, id);
}

#[sqlx::test]
async fn post_with_an_increase_creates_the_stock_row_and_moves_stock(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let item = seeded_item(&pool, owner.tenant, "AGUA-600").await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, item, "4.000").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let posted = post_count(&pool, &owner, id).await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    let adjustments = posted.body["data"]["adjustments"].as_array().unwrap();
    assert_eq!(adjustments.len(), 1);
    assert_eq!(adjustments[0]["item"]["id"], item.to_string());
    assert_eq!(adjustments[0]["item"]["name"], "AGUA-600");
    assert_eq!(adjustments[0]["delta"], "4.000");

    let quantity: rust_decimal::Decimal = sqlx::query_scalar(
        "SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $2",
    )
    .bind(item)
    .bind(location)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(quantity, rust_decimal::Decimal::from(4));

    let (kind, reason, to): (String, Option<String>, Option<Uuid>) = sqlx::query_as(
        "SELECT m.type, m.reason, m.to_location_id
         FROM stock_movements m
         JOIN stock_operations o ON o.id = m.operation_id
         WHERE o.type = 'COUNT'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kind, "ADJUSTMENT");
    assert_eq!(reason.as_deref(), Some("count"));
    assert_eq!(to, Some(location));
}

#[sqlx::test]
async fn post_adjusts_an_inactive_item_down(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let (location, item) = stocked_room(&pool, tenant).await;
    sqlx::query("UPDATE items SET is_active = false WHERE id = $1")
        .bind(item)
        .execute(&pool)
        .await
        .unwrap();
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, item, "0").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let posted = post_count(&pool, &owner, id).await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    assert_eq!(posted.body["data"]["adjustments"][0]["delta"], "-5.000");

    let quantity: rust_decimal::Decimal = sqlx::query_scalar(
        "SELECT quantity FROM stock_levels WHERE item_id = $1 AND location_id = $2",
    )
    .bind(item)
    .bind(location)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(quantity, rust_decimal::Decimal::ZERO);
}

#[sqlx::test]
async fn post_with_no_differences_creates_no_operation_and_marks_the_count_posted(pool: PgPool) {
    let owner = owner();
    let (location, item) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, item, "5.000").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let posted = post_count(&pool, &owner, id).await;
    assert_eq!(posted.status, StatusCode::OK, "{}", posted.body);
    assert!(posted.body["data"]["operationId"].is_null());
    assert_eq!(
        posted.body["data"]["adjustments"].as_array().unwrap().len(),
        0
    );

    let operations: i64 =
        sqlx::query_scalar("SELECT count(*) FROM stock_operations WHERE type = 'COUNT'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(operations, 0);

    let movements: i64 = sqlx::query_scalar("SELECT count(*) FROM stock_movements")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(movements, 0);
}

#[sqlx::test]
async fn posting_a_count_twice_is_a_rule_violation(pool: PgPool) {
    let owner = owner();
    let (location, _) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;

    let first = post_count(&pool, &owner, id).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    let second = post_count(&pool, &owner, id).await;
    assert_eq!(second.status, StatusCode::BAD_REQUEST, "{}", second.body);
    assert_eq!(second.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn post_with_a_missing_count_is_not_found(pool: PgPool) {
    let owner = owner();

    let reply = post_count(&pool, &owner, Uuid::now_v7()).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "COUNT_NOT_FOUND");
}

#[sqlx::test]
async fn post_with_an_out_of_scope_count_is_not_found(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let scoped =
        owner.scoped_colleague(&["INVENTORY_VIEW", "INVENTORY_MOVEMENT_CREATE"], &["prop"]);
    seed_scoped_location(&pool, tenant, "prop").await;
    let other = room(&pool, tenant, "Other").await;

    let id = open_count(&pool, &owner, other).await;

    let reply = post_count(&pool, &scoped, id).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "COUNT_NOT_FOUND");
}

#[sqlx::test]
async fn cancel_sets_cancelled_and_freezes_lines(pool: PgPool) {
    let owner = owner();
    let (location, item) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;

    let reply = record_lines(&pool, &owner, id, item, "2.000").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);

    let cancelled = cancel_count(&pool, &owner, id).await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);
    assert_eq!(cancelled.body["data"]["status"], "CANCELLED");

    let reply = record_lines(&pool, &owner, id, item, "2.000").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.body);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");

    let (action, entity_id): (String, Uuid) = sqlx::query_as(
        "SELECT action, entity_id FROM audit_log WHERE action = 'STOCK_COUNT_CANCELLED'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(action, "STOCK_COUNT_CANCELLED");
    assert_eq!(entity_id, id);
}

#[sqlx::test]
async fn cancel_twice_is_a_rule_violation(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let id = open_count(&pool, &owner, location).await;

    let first = cancel_count(&pool, &owner, id).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.body);
    let second = cancel_count(&pool, &owner, id).await;
    assert_eq!(second.status, StatusCode::BAD_REQUEST, "{}", second.body);
    assert_eq!(second.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn cancel_with_a_missing_count_is_not_found(pool: PgPool) {
    let owner = owner();

    let reply = cancel_count(&pool, &owner, Uuid::now_v7()).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "COUNT_NOT_FOUND");
}

#[sqlx::test]
async fn record_lines_needs_the_move_permission(pool: PgPool) {
    let owner = owner();
    let (location, item) = stocked_room(&pool, owner.tenant).await;
    let id = open_count(&pool, &owner, location).await;
    let view_only = owner.colleague(&["INVENTORY_VIEW"]);

    let reply = record_lines(&pool, &view_only, id, item, "5.000").await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.body);
}

#[sqlx::test]
async fn record_lines_with_an_out_of_scope_count_is_not_found(pool: PgPool) {
    let owner = owner();
    let tenant = owner.tenant;
    let scoped =
        owner.scoped_colleague(&["INVENTORY_VIEW", "INVENTORY_MOVEMENT_CREATE"], &["prop"]);
    seed_scoped_location(&pool, tenant, "prop").await;
    let other = room(&pool, tenant, "Other").await;
    let item = seeded_item(&pool, tenant, "AGUA-600").await;

    let id = open_count(&pool, &owner, other).await;

    let reply = record_lines(&pool, &scoped, id, item, "5.000").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND, "{}", reply.body);
    assert_eq!(reply.body["code"], "COUNT_NOT_FOUND");
}

#[sqlx::test]
async fn post_and_cancel_need_the_move_permission(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;
    let id = open_count(&pool, &owner, location).await;
    let view_only = owner.colleague(&["INVENTORY_VIEW"]);

    let post_reply = post_count(&pool, &view_only, id).await;
    assert_eq!(
        post_reply.status,
        StatusCode::FORBIDDEN,
        "{}",
        post_reply.body
    );

    let cancel_reply = cancel_count(&pool, &view_only, id).await;
    assert_eq!(
        cancel_reply.status,
        StatusCode::FORBIDDEN,
        "{}",
        cancel_reply.body
    );
}

#[sqlx::test]
async fn open_again_after_cancel_is_allowed(pool: PgPool) {
    let owner = owner();
    let location = room(&pool, owner.tenant, "Room").await;

    let id = open_count(&pool, &owner, location).await;
    let cancelled = cancel_count(&pool, &owner, id).await;
    assert_eq!(cancelled.status, StatusCode::OK, "{}", cancelled.body);

    open_count(&pool, &owner, location).await;
}
