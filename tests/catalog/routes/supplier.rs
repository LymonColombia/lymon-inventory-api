use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{Caller, app, call, insert_item, owner, send};

fn acme() -> Value {
    json!({
        "name": "Acme",
        "contactEmail": " Sales@Acme.CO ",
        "contactPhone": "3001234567",
        "country": "CO",
        "city": "Medellín",
        "nit": "900123-a"
    })
}

async fn create(pool: &PgPool, caller: &Caller, body: Value) -> Value {
    let reply = send(
        app(pool.clone()),
        call("POST", "/v1/suppliers", caller, Some(body)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["data"].clone()
}

async fn category(pool: &PgPool, caller: &Caller) -> String {
    let reply = send(
        app(pool.clone()),
        call(
            "POST",
            "/v1/categories",
            caller,
            Some(json!({"name": "Minibar"})),
        ),
    )
    .await;
    reply.body["data"]["id"].as_str().unwrap().to_string()
}

#[sqlx::test]
async fn creates_a_normalized_supplier(pool: PgPool) {
    let supplier = create(&pool, &owner(), acme()).await;
    assert_eq!(supplier["contactEmail"], "sales@acme.co");
    assert_eq!(supplier["nit"], "900123-A");
}

#[sqlx::test]
async fn the_nit_is_unique_per_tenant(pool: PgPool) {
    let owner = owner();
    create(&pool, &owner, acme()).await;
    let mut again = acme();
    again["nit"] = json!("900123-A");
    let reply = send(
        app(pool.clone()),
        call("POST", "/v1/suppliers", &owner, Some(again)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.body["code"], "SUPPLIER_NIT_TAKEN");
}

#[sqlx::test]
async fn a_bad_email_is_a_validation_error(pool: PgPool) {
    let mut body = acme();
    body["contactEmail"] = json!("sales team@acme.co");
    let reply = send(
        app(pool),
        call("POST", "/v1/suppliers", &owner(), Some(body)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["code"], "VALIDATION_ERROR");
}

#[sqlx::test]
async fn shows_one_supplier_of_its_own_tenant(pool: PgPool) {
    let owner = owner();
    let supplier = create(&pool, &owner, acme()).await;
    let uri = format!("/v1/suppliers/{}", supplier["id"].as_str().unwrap());

    let reply = send(app(pool.clone()), call("GET", &uri, &owner, None)).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["data"]["name"], "Acme");

    let reply = send(
        app(pool.clone()),
        call("GET", &uri, &crate::common::http::owner(), None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "SUPPLIER_NOT_FOUND");

    let reply = send(
        app(pool),
        call(
            "GET",
            &format!("/v1/suppliers/{}", Uuid::now_v7()),
            &owner,
            None,
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn lists_and_filters_by_name_or_nit(pool: PgPool) {
    let owner = owner();
    create(&pool, &owner, acme()).await;
    let mut other = acme();
    other["name"] = json!("Bebidas SAS");
    other["nit"] = json!("800555");
    create(&pool, &owner, other).await;

    for (q, expected) in [
        ("acme", "Acme"),
        ("800555", "Bebidas SAS"),
        ("123-a", "Acme"),
    ] {
        let reply = send(
            app(pool.clone()),
            call("GET", &format!("/v1/suppliers?q={q}"), &owner, None),
        )
        .await;
        let items = reply.body["data"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{q}");
        assert_eq!(items[0]["name"], expected, "{q}");
    }
}

#[sqlx::test]
async fn patch_changes_only_what_is_sent(pool: PgPool) {
    let owner = owner();
    let supplier = create(&pool, &owner, acme()).await;
    let uri = format!("/v1/suppliers/{}", supplier["id"].as_str().unwrap());
    let reply = send(
        app(pool),
        call("PATCH", &uri, &owner, Some(json!({"city": "Bogotá"}))),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["data"]["city"], "Bogotá");
    assert_eq!(reply.body["data"]["nit"], "900123-A");
}

#[sqlx::test]
async fn delete_refuses_while_items_have_it_unless_asked_to_unassign(pool: PgPool) {
    let owner = owner();
    let supplier = create(&pool, &owner, acme()).await;
    let supplier_id = supplier["id"].as_str().unwrap();
    let item = insert_item(
        &pool,
        owner.tenant,
        &category(&pool, &owner).await,
        Some(supplier_id),
    )
    .await;
    let uri = format!("/v1/suppliers/{supplier_id}");

    let reply = send(app(pool.clone()), call("DELETE", &uri, &owner, None)).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.body["code"], "SUPPLIER_HAS_ITEMS");

    let reply = send(
        app(pool.clone()),
        call("DELETE", &format!("{uri}?unassignItems=true"), &owner, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);

    let supplier_of_item: Option<Uuid> =
        sqlx::query_scalar("SELECT supplier_id FROM items WHERE id = $1")
            .bind(item)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(supplier_of_item, None);
    let reply = send(app(pool.clone()), call("GET", &uri, &owner, None)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);

    let actions: Vec<String> =
        sqlx::query_scalar("SELECT action FROM audit_log ORDER BY created_at, action")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(actions.contains(&"ITEM_UPDATED".to_string()), "{actions:?}");
    assert!(
        actions.contains(&"SUPPLIER_DELETED".to_string()),
        "{actions:?}"
    );
}
