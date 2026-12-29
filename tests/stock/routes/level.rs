use axum::http::StatusCode;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{Caller, app, call, insert_item, owner, send};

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
