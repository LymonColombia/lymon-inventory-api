use std::str::FromStr;

use axum::http::StatusCode;
use rust_decimal::Decimal;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{Caller, Reply, app, call, owner, send};

async fn post(pool: &PgPool, caller: &Caller, uri: &str, body: Value) -> Reply {
    send(app(pool.clone()), call("POST", uri, caller, Some(body))).await
}

async fn get(pool: &PgPool, caller: &Caller, uri: &str) -> Reply {
    send(app(pool.clone()), call("GET", uri, caller, None)).await
}

async fn id_of(reply: Reply) -> String {
    assert!(reply.status.is_success(), "{} {}", reply.status, reply.body);
    reply.body["data"]["id"].as_str().unwrap().to_string()
}

async fn category(pool: &PgPool, caller: &Caller, name: &str) -> String {
    id_of(post(pool, caller, "/v1/categories", json!({"name": name})).await).await
}

async fn supplier(pool: &PgPool, caller: &Caller, nit: &str) -> String {
    let body = json!({
        "name": format!("Supplier {nit}"),
        "contactEmail": "sales@acme.co",
        "contactPhone": "300",
        "country": "CO",
        "city": "Medellín",
        "nit": nit
    });
    id_of(post(pool, caller, "/v1/suppliers", body).await).await
}

fn water(category: &str) -> Value {
    json!({
        "sku": "AGUA-600",
        "barcode": "7701234",
        "name": "Agua 600ml",
        "categoryId": category,
        "kind": "CONSUMABLE",
        "isSellable": true,
        "salePrice": "3500.00",
        "unit": "bottle",
        "minStock": "5"
    })
}

fn dec(value: &Value) -> Decimal {
    Decimal::from_str(value.as_str().expect("decimals are strings")).unwrap()
}

/// Puts `quantity` of the item in a new location, straight in the table.
async fn stock(pool: &PgPool, tenant: Uuid, item: &str, quantity: i64) {
    let location = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO locations (id, tenant_id, kind, name) VALUES ($1, $2, 'STORAGE', 'Bodega')",
    )
    .bind(location)
    .bind(tenant)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity)
         VALUES ($1, $2::uuid, $3, $4)",
    )
    .bind(tenant)
    .bind(item)
    .bind(location)
    .bind(Decimal::from(quantity))
    .execute(pool)
    .await
    .unwrap();
}

#[sqlx::test]
async fn creates_an_item_with_names_and_stock(pool: PgPool) {
    let owner = owner();
    let minibar = category(&pool, &owner, "Minibar").await;
    let acme = supplier(&pool, &owner, "900").await;
    let mut body = water(&minibar);
    body["supplierId"] = json!(acme);

    let reply = post(&pool, &owner, "/v1/items", body).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let item = &reply.body["data"];
    assert_eq!(item["category"], json!({"id": minibar, "name": "Minibar"}));
    assert_eq!(
        item["supplier"],
        json!({"id": acme, "name": "Supplier 900"})
    );
    assert_eq!(dec(&item["salePrice"]), Decimal::new(350000, 2));
    assert_eq!(dec(&item["totalStock"]), Decimal::ZERO);
    assert_eq!(item["lowStock"], true);
    assert_eq!(item["isActive"], true);

    let action: String =
        sqlx::query_scalar("SELECT action FROM audit_log WHERE entity_type = 'ITEM'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(action, "ITEM_CREATED");
}

#[sqlx::test]
async fn the_category_and_supplier_must_be_the_tenants_and_alive(pool: PgPool) {
    let owner = owner();
    let stranger = crate::common::http::owner();
    let theirs = category(&pool, &stranger, "Theirs").await;

    let reply = post(&pool, &owner, "/v1/items", water(&theirs)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "CATEGORY_NOT_FOUND");

    let deleted = category(&pool, &owner, "Old").await;
    send(
        app(pool.clone()),
        call("DELETE", &format!("/v1/categories/{deleted}"), &owner, None),
    )
    .await;
    let reply = post(&pool, &owner, "/v1/items", water(&deleted)).await;
    assert_eq!(reply.body["code"], "CATEGORY_NOT_FOUND");

    let mine = category(&pool, &owner, "Minibar").await;
    let mut body = water(&mine);
    body["supplierId"] = json!(supplier(&pool, &stranger, "800").await);
    let reply = post(&pool, &owner, "/v1/items", body).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "SUPPLIER_NOT_FOUND");
}

#[sqlx::test]
async fn rules_and_duplicates_are_refused(pool: PgPool) {
    let owner = owner();
    let minibar = category(&pool, &owner, "Minibar").await;

    let mut asset = water(&minibar);
    asset["kind"] = json!("ASSET");
    let reply = post(&pool, &owner, "/v1/items", asset).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");

    post(&pool, &owner, "/v1/items", water(&minibar)).await;
    let reply = post(&pool, &owner, "/v1/items", water(&minibar)).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.body["code"], "ITEM_SKU_TAKEN");

    let mut same_barcode = water(&minibar);
    same_barcode["sku"] = json!("OTHER");
    let reply = post(&pool, &owner, "/v1/items", same_barcode).await;
    assert_eq!(reply.body["code"], "ITEM_BARCODE_TAKEN");
}

#[sqlx::test]
async fn lists_with_filters(pool: PgPool) {
    let owner = owner();
    let minibar = category(&pool, &owner, "Minibar").await;
    let water_id = id_of(post(&pool, &owner, "/v1/items", water(&minibar)).await).await;
    let towel = json!({
        "sku": "TOALLA", "name": "Toalla", "categoryId": minibar,
        "kind": "ASSET", "unit": "unit", "minStock": "0"
    });
    let towel_id = id_of(post(&pool, &owner, "/v1/items", towel).await).await;
    stock(&pool, owner.tenant, &water_id, 3).await;
    stock(&pool, owner.tenant, &water_id, 1).await;
    stock(&pool, owner.tenant, &towel_id, 20).await;

    let names = |reply: &Reply| -> Vec<String> {
        reply.body["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_string())
            .collect()
    };
    let all = get(&pool, &owner, "/v1/items").await;
    assert_eq!(names(&all), ["Agua 600ml", "Toalla"]);
    assert_eq!(
        dec(&all.body["data"]["items"][0]["totalStock"]),
        Decimal::from(4)
    );

    for (query, expected) in [
        ("q=agua-6", vec!["Agua 600ml"]),
        ("q=7701", vec!["Agua 600ml"]),
        ("kind=ASSET", vec!["Toalla"]),
        ("sellable=true", vec!["Agua 600ml"]),
        // Water has 4 against a threshold of 5; the towel has no threshold.
        ("lowStock=true", vec!["Agua 600ml"]),
        ("lowStock=false", vec!["Toalla"]),
        ("active=false", vec![]),
    ] {
        let reply = get(&pool, &owner, &format!("/v1/items?{query}")).await;
        assert_eq!(reply.status, StatusCode::OK, "{query} {}", reply.body);
        assert_eq!(names(&reply), expected, "{query}");
    }

    let other_tenant = get(&pool, &crate::common::http::owner(), "/v1/items").await;
    assert_eq!(other_tenant.body["data"]["pagination"]["total"], 0);
}

#[sqlx::test]
async fn patch_clears_deactivates_and_checks_references(pool: PgPool) {
    let owner = owner();
    let minibar = category(&pool, &owner, "Minibar").await;
    let mut body = water(&minibar);
    body["supplierId"] = json!(supplier(&pool, &owner, "900").await);
    let id = id_of(post(&pool, &owner, "/v1/items", body).await).await;
    let uri = format!("/v1/items/{id}");

    let reply = send(
        app(pool.clone()),
        call(
            "PATCH",
            &uri,
            &owner,
            Some(json!({"supplierId": null, "isActive": false})),
        ),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(reply.body["data"]["supplier"].is_null());
    assert_eq!(reply.body["data"]["isActive"], false);
    assert_eq!(reply.body["data"]["sku"], "AGUA-600");

    let reply = send(
        app(pool.clone()),
        call(
            "PATCH",
            &uri,
            &owner,
            Some(json!({"categoryId": Uuid::now_v7()})),
        ),
    )
    .await;
    assert_eq!(reply.body["code"], "CATEGORY_NOT_FOUND");
}

#[sqlx::test]
async fn shows_one_item_of_its_own_tenant(pool: PgPool) {
    let owner = owner();
    let minibar = category(&pool, &owner, "Minibar").await;
    let id = id_of(post(&pool, &owner, "/v1/items", water(&minibar)).await).await;
    let uri = format!("/v1/items/{id}");
    assert_eq!(get(&pool, &owner, &uri).await.status, StatusCode::OK);
    let reply = get(&pool, &crate::common::http::owner(), &uri).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "ITEM_NOT_FOUND");
}

#[sqlx::test]
async fn delete_only_once_the_stock_is_gone(pool: PgPool) {
    let owner = owner();
    let minibar = category(&pool, &owner, "Minibar").await;
    let stocked = id_of(post(&pool, &owner, "/v1/items", water(&minibar)).await).await;
    stock(&pool, owner.tenant, &stocked, 2).await;
    let reply = send(
        app(pool.clone()),
        call("DELETE", &format!("/v1/items/{stocked}"), &owner, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.body["code"], "ITEM_HAS_STOCK");

    let mut empty = water(&minibar);
    empty["sku"] = json!("EMPTY");
    empty["barcode"] = json!(null);
    let empty = id_of(post(&pool, &owner, "/v1/items", empty).await).await;
    let reply = send(
        app(pool.clone()),
        call("DELETE", &format!("/v1/items/{empty}"), &owner, None),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let reply = get(&pool, &owner, &format!("/v1/items/{empty}")).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn a_suppliers_items(pool: PgPool) {
    let owner = owner();
    let minibar = category(&pool, &owner, "Minibar").await;
    let acme = supplier(&pool, &owner, "900").await;
    let mut supplied = water(&minibar);
    supplied["supplierId"] = json!(acme);
    post(&pool, &owner, "/v1/items", supplied).await;
    let mut other = water(&minibar);
    other["sku"] = json!("OTHER");
    other["barcode"] = json!(null);
    post(&pool, &owner, "/v1/items", other).await;

    let reply = get(&pool, &owner, &format!("/v1/suppliers/{acme}/items")).await;
    assert_eq!(reply.status, StatusCode::OK);
    let items = reply.body["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["sku"], "AGUA-600");

    let reply = get(
        &pool,
        &owner,
        &format!("/v1/suppliers/{}/items", Uuid::now_v7()),
    )
    .await;
    assert_eq!(reply.body["code"], "SUPPLIER_NOT_FOUND");
}

#[sqlx::test]
async fn a_viewer_reads_but_cannot_write(pool: PgPool) {
    let owner = owner();
    let viewer = owner.colleague(&["INVENTORY_VIEW"]);
    assert_eq!(
        get(&pool, &viewer, "/v1/items").await.status,
        StatusCode::OK
    );
    let minibar = category(&pool, &owner, "Minibar").await;
    let reply = post(&pool, &viewer, "/v1/items", water(&minibar)).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}
