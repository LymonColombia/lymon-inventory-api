use axum::http::StatusCode;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::http::{
    Caller, Reply, SERVICE_KEY, app, app_with_service_key, call, insert_item, owner, send,
    service_call,
};

async fn request(
    pool: &PgPool,
    method: &str,
    uri: &str,
    caller: &Caller,
    body: Option<Value>,
) -> Reply {
    send(app(pool.clone()), call(method, uri, caller, body)).await
}

async fn create(pool: &PgPool, caller: &Caller, body: Value) -> Value {
    let reply = request(pool, "POST", "/v1/locations", caller, Some(body)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    reply.body["data"].clone()
}

/// A hotel synced from LyHost (ref lyhost/hotel/{hotel}) with one room inside.
async fn hotel_with_room(
    pool: &PgPool,
    owner: &Caller,
    hotel: &str,
    room: &str,
) -> (String, String) {
    let reply = request(
        pool,
        "PUT",
        &format!("/v1/locations/by-ref/lyhost/hotel/{hotel}"),
        owner,
        Some(json!({"kind": "SITE", "subtype": "hotel", "name": format!("Hotel {hotel}")})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let hotel_id = reply.body["data"]["id"].as_str().unwrap().to_string();
    let reply = request(
        pool,
        "PUT",
        &format!("/v1/locations/by-ref/lyhost/hotel_room/{room}"),
        owner,
        Some(json!({
            "kind": "SPACE", "subtype": "room", "name": format!("Hab {room}"),
            "parentRef": {"source": "lyhost", "type": "hotel", "id": hotel}
        })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    (
        hotel_id,
        reply.body["data"]["id"].as_str().unwrap().to_string(),
    )
}

fn names(reply: &Reply) -> Vec<String> {
    let mut names: Vec<String> = reply.body["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    names
}

#[sqlx::test]
async fn creates_a_tree_and_returns_it_nested(pool: PgPool) {
    let owner = owner();
    let hotel = create(
        &pool,
        &owner,
        json!({"kind": "SITE", "subtype": "hotel", "name": "Hotel Sol"}),
    )
    .await;
    assert_eq!(hotel["subtype"], "HOTEL");
    let storeroom = create(
        &pool,
        &owner,
        json!({"kind": "STORAGE", "name": "Bodega", "parentId": hotel["id"]}),
    )
    .await;
    create(
        &pool,
        &owner,
        json!({
            "kind": "SPACE", "name": "Hab 201", "code": "201",
            "parentId": hotel["id"], "restockFromLocationId": storeroom["id"]
        }),
    )
    .await;

    let reply = request(&pool, "GET", "/v1/locations?tree=true", &owner, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    let roots = reply.body["data"].as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["name"], "Hotel Sol");
    let children: Vec<&str> = roots[0]["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(children, ["Bodega", "Hab 201"]);

    let reply = request(&pool, "GET", "/v1/locations?q=201", &owner, None).await;
    assert_eq!(names(&reply), ["Hab 201"]);
}

#[sqlx::test]
async fn a_location_cannot_move_inside_itself(pool: PgPool) {
    let owner = owner();
    let (hotel, room) = hotel_with_room(&pool, &owner, "h1", "r1").await;
    let reply = request(
        &pool,
        "PATCH",
        &format!("/v1/locations/{hotel}"),
        &owner,
        Some(json!({"parentId": room})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["code"], "DOMAIN_RULE_VIOLATION");
}

#[sqlx::test]
async fn by_ref_creates_then_updates(pool: PgPool) {
    let owner = owner();
    let (_, room) = hotel_with_room(&pool, &owner, "h1", "r1").await;
    let reply = request(
        &pool,
        "PUT",
        "/v1/locations/by-ref/lyhost/hotel_room/r1",
        &owner,
        Some(json!({
            "kind": "SPACE", "name": "Hab 201 (renamed)",
            "parentRef": {"source": "lyhost", "type": "hotel", "id": "h1"}
        })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["data"]["id"], room.as_str());
    assert_eq!(reply.body["data"]["name"], "Hab 201 (renamed)");
    assert_eq!(
        reply.body["data"]["externalRef"],
        json!({"source": "lyhost", "type": "hotel_room", "id": "r1"})
    );

    let reply = request(
        &pool,
        "PUT",
        "/v1/locations/by-ref/lyhost/hotel_room/r2",
        &owner,
        Some(json!({
            "kind": "SPACE", "name": "Orphan",
            "parentRef": {"source": "lyhost", "type": "hotel", "id": "missing"}
        })),
    )
    .await;
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");

    let reply = request(
        &pool,
        "PUT",
        "/v1/locations/by-ref/lyhost/hotel_room/r3",
        &owner,
        Some(json!({
            "kind": "SPACE", "name": "Both", "parentId": room,
            "parentRef": {"source": "lyhost", "type": "hotel", "id": "h1"}
        })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

#[sqlx::test]
async fn a_scoped_user_reaches_only_their_properties(pool: PgPool) {
    let owner = owner();
    let (h1, r1) = hotel_with_room(&pool, &owner, "h1", "r1").await;
    let (_, r2) = hotel_with_room(&pool, &owner, "h2", "r2").await;
    let staff = owner.scoped_colleague(&["INVENTORY_MANAGE"], &["h1"]);

    let reply = request(&pool, "GET", "/v1/locations", &staff, None).await;
    assert_eq!(names(&reply), ["Hab r1", "Hotel h1"]);
    assert_eq!(
        request(&pool, "GET", &format!("/v1/locations/{r1}"), &staff, None)
            .await
            .status,
        StatusCode::OK
    );
    let reply = request(&pool, "GET", &format!("/v1/locations/{r2}"), &staff, None).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.body["code"], "LOCATION_NOT_FOUND");

    // Inside their hotel: allowed. At the top level, or under another hotel: not.
    let reply = request(
        &pool,
        "POST",
        "/v1/locations",
        &staff,
        Some(json!({"kind": "STORAGE", "name": "Bodega h1", "parentId": h1})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let reply = request(
        &pool,
        "POST",
        "/v1/locations",
        &staff,
        Some(json!({"kind": "SITE", "name": "New hotel"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = request(
        &pool,
        "POST",
        "/v1/locations",
        &staff,
        Some(json!({"kind": "SPACE", "name": "Sneaky", "parentId": r2})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);

    // Their hotel sits at the top level: they can edit it, but not move a
    // location up there.
    let reply = request(
        &pool,
        "PATCH",
        &format!("/v1/locations/{h1}"),
        &staff,
        Some(json!({"name": "Hotel h1 renamed"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    let reply = request(
        &pool,
        "PATCH",
        &format!("/v1/locations/{r1}"),
        &staff,
        Some(json!({"parentId": null})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

#[sqlx::test]
async fn delete_waits_for_children_stock_and_restock_links(pool: PgPool) {
    let owner = owner();
    let (hotel, room) = hotel_with_room(&pool, &owner, "h1", "r1").await;
    let delete = |id: String| {
        let pool = pool.clone();
        let owner = owner.clone();
        async move {
            request(
                &pool,
                "DELETE",
                &format!("/v1/locations/{id}"),
                &owner,
                None,
            )
            .await
        }
    };

    assert_eq!(
        delete(hotel.clone()).await.body["code"],
        "LOCATION_HAS_CHILDREN"
    );

    let storeroom = create(
        &pool,
        &owner,
        json!({"kind": "STORAGE", "name": "Bodega", "parentId": hotel}),
    )
    .await;
    let storeroom = storeroom["id"].as_str().unwrap().to_string();
    request(
        &pool,
        "PATCH",
        &format!("/v1/locations/{room}"),
        &owner,
        Some(json!({"restockFromLocationId": storeroom})),
    )
    .await;
    assert_eq!(
        delete(storeroom.clone()).await.body["code"],
        "LOCATION_IS_RESTOCK_SOURCE"
    );

    let category = request(
        &pool,
        "POST",
        "/v1/categories",
        &owner,
        Some(json!({"name": "Minibar"})),
    )
    .await
    .body["data"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let item = insert_item(&pool, owner.tenant, &category, None).await;
    sqlx::query(
        "INSERT INTO stock_levels (tenant_id, item_id, location_id, quantity) VALUES ($1, $2, $3::uuid, 2)",
    )
    .bind(owner.tenant)
    .bind(item)
    .bind(&room)
    .execute(&pool)
    .await
    .unwrap();
    assert_eq!(
        delete(room.clone()).await.body["code"],
        "LOCATION_HAS_STOCK"
    );

    let empty = create(
        &pool,
        &owner,
        json!({"kind": "SPACE", "name": "Empty", "parentId": hotel}),
    )
    .await;
    let reply = delete(empty["id"].as_str().unwrap().to_string()).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
}

#[sqlx::test]
async fn the_lyhost_backend_syncs_with_the_service_key(pool: PgPool) {
    let tenant = Uuid::now_v7();
    let body = json!({"kind": "SITE", "subtype": "hotel", "name": "Hotel Sol"});
    let uri = "/v1/locations/by-ref/lyhost/hotel/h1";

    let reply = send(
        app_with_service_key(pool.clone()),
        service_call("PUT", uri, SERVICE_KEY, tenant, Some(body.clone())),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.body);
    let actor: String = sqlx::query_scalar("SELECT actor_email FROM audit_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(actor, "backend@lyhost.co");

    let reply = send(
        app_with_service_key(pool.clone()),
        service_call("PUT", uri, "wrong-key", tenant, Some(body.clone())),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.body["message"], "Invalid service key");

    // Service calls are off unless SERVICE_KEY is set.
    let reply = send(
        app(pool),
        service_call("PUT", uri, SERVICE_KEY, tenant, Some(body)),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}
