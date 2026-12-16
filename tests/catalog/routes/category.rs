use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::http::{Caller, app, call, insert_item, owner, send};

async fn create(pool: &PgPool, caller: &Caller, body: Value) -> Value {
    let reply = send(
        app(pool.clone()),
        call("POST", "/v1/categories", caller, Some(body)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["data"].clone()
}

#[sqlx::test]
async fn creates_a_category_and_audits_it(pool: PgPool) {
    let owner = owner();
    let category = create(
        &pool,
        &owner,
        json!({"name": "  Minibar ", "description": "Drinks"}),
    )
    .await;
    assert_eq!(category["name"], "Minibar");
    assert_eq!(category["description"], "Drinks");

    let action: String = sqlx::query_scalar("SELECT action FROM audit_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(action, "CATEGORY_CREATED");
}

#[sqlx::test]
async fn names_are_unique_per_tenant_ignoring_case(pool: PgPool) {
    let owner = owner();
    create(&pool, &owner, json!({"name": "Minibar"})).await;
    let reply = send(
        app(pool.clone()),
        call(
            "POST",
            "/v1/categories",
            &owner,
            Some(json!({"name": "MINIBAR"})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.body["code"], "CATEGORY_NAME_TAKEN");

    // Another tenant can use the same name.
    create(
        &pool,
        &crate::common::http::owner(),
        json!({"name": "Minibar"}),
    )
    .await;
}

#[sqlx::test]
async fn a_blank_name_is_a_validation_error(pool: PgPool) {
    let reply = send(
        app(pool),
        call(
            "POST",
            "/v1/categories",
            &owner(),
            Some(json!({"name": "  "})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["code"], "VALIDATION_ERROR");
}

#[sqlx::test]
async fn lists_its_own_tenant_by_name_with_a_filter(pool: PgPool) {
    let owner = owner();
    for name in ["Minibar", "Amenities", "Bar Terraza"] {
        create(&pool, &owner, json!({"name": name})).await;
    }
    create(
        &pool,
        &crate::common::http::owner(),
        json!({"name": "Other tenant"}),
    )
    .await;

    let reply = send(
        app(pool.clone()),
        call("GET", "/v1/categories", &owner, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let names: Vec<&str> = reply.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Amenities", "Bar Terraza", "Minibar"]);
    assert_eq!(reply.body["data"]["pagination"]["total"], 3);

    let reply = send(
        app(pool.clone()),
        call("GET", "/v1/categories?q=BAR&limit=1&page=2", &owner, None),
    )
    .await;
    assert_eq!(reply.body["data"]["items"][0]["name"], "Minibar");
    assert_eq!(
        reply.body["data"]["pagination"],
        json!({"page": 2, "limit": 1, "total": 2, "totalPages": 2})
    );
}

#[sqlx::test]
async fn a_bad_page_is_a_validation_error(pool: PgPool) {
    let reply = send(
        app(pool),
        call("GET", "/v1/categories?limit=500", &owner(), None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["code"], "VALIDATION_ERROR");
}

#[sqlx::test]
async fn patch_changes_only_what_is_sent(pool: PgPool) {
    let owner = owner();
    let category = create(
        &pool,
        &owner,
        json!({"name": "Minibar", "description": "Drinks"}),
    )
    .await;
    let uri = format!("/v1/categories/{}", category["id"].as_str().unwrap());

    let reply = send(
        app(pool.clone()),
        call("PATCH", &uri, &owner, Some(json!({"description": null}))),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["data"]["name"], "Minibar");
    assert!(reply.body["data"]["description"].is_null());

    let (before, after): (Value, Value) = sqlx::query_as(
        "SELECT before_value, after_value FROM audit_log WHERE action = 'CATEGORY_UPDATED'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(before, json!({"description": "Drinks"}));
    assert_eq!(after, json!({"description": null}));
}

#[sqlx::test]
async fn another_tenants_category_is_not_found(pool: PgPool) {
    let category = create(&pool, &owner(), json!({"name": "Minibar"})).await;
    let uri = format!("/v1/categories/{}", category["id"].as_str().unwrap());
    let reply = send(
        app(pool),
        call("PATCH", &uri, &owner(), Some(json!({"name": "Mine"}))),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "CATEGORY_NOT_FOUND");
}

#[sqlx::test]
async fn delete_is_refused_while_items_use_it(pool: PgPool) {
    let owner = owner();
    let used = create(&pool, &owner, json!({"name": "Minibar"})).await;
    let used_id = used["id"].as_str().unwrap();
    insert_item(&pool, owner.tenant, used_id, None).await;

    let reply = send(
        app(pool.clone()),
        call("DELETE", &format!("/v1/categories/{used_id}"), &owner, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.body["code"], "CATEGORY_HAS_ITEMS");

    let unused = create(&pool, &owner, json!({"name": "Spare"})).await;
    let uri = format!("/v1/categories/{}", unused["id"].as_str().unwrap());
    let reply = send(app(pool.clone()), call("DELETE", &uri, &owner, None)).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);

    // Gone from the list, and its name is free again.
    let reply = send(
        app(pool.clone()),
        call("GET", "/v1/categories", &owner, None),
    )
    .await;
    assert_eq!(reply.body["data"]["pagination"]["total"], 1);
    create(&pool, &owner, json!({"name": "Spare"})).await;
}

#[sqlx::test]
async fn permissions_are_checked(pool: PgPool) {
    let owner = owner();
    let viewer = owner.colleague(&["INVENTORY_VIEW"]);
    let reply = send(
        app(pool.clone()),
        call("GET", "/v1/categories", &viewer, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);

    let reply = send(
        app(pool.clone()),
        call(
            "POST",
            "/v1/categories",
            &viewer,
            Some(json!({"name": "X"})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    let nobody = owner.colleague(&["RESERVATION_VIEW"]);
    let reply = send(
        app(pool.clone()),
        call("GET", "/v1/categories", &nobody, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    let reply = send(app(pool), crate::common::http::get("/v1/categories")).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}
