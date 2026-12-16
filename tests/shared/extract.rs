use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header::CONTENT_TYPE},
    routing::{get, post},
};
use serde::Deserialize;
use uuid::Uuid;

use lymon_inventory_api::shared::extract::{Json, Path, Query};

use crate::common::http::send;

#[derive(Debug, Deserialize)]
struct Body1 {
    #[allow(dead_code)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct Filter {
    #[allow(dead_code)]
    limit: Option<u32>,
}

fn app() -> Router {
    Router::new()
        .route("/things/{id}", get(|Path(_id): Path<Uuid>| async { "ok" }))
        .route("/things", get(|Query(_q): Query<Filter>| async { "ok" }))
        .route("/things", post(|Json(_b): Json<Body1>| async { "ok" }))
}

fn json_post(body: &'static str) -> Request<Body> {
    Request::post("/things")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap()
}

#[tokio::test]
async fn bad_input_answers_400_in_the_api_shape() {
    let requests = [
        Request::get("/things/not-a-uuid")
            .body(Body::empty())
            .unwrap(),
        Request::get("/things?limit=ten")
            .body(Body::empty())
            .unwrap(),
        json_post("{\"name\": 5}"),
        json_post("{not json"),
    ];
    for request in requests {
        let uri = request.uri().to_string();
        let reply = send(app(), request).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(reply.body["code"], "VALIDATION_ERROR", "{uri}");
        assert_eq!(reply.body["statusCode"], 400, "{uri}");
        assert!(reply.body["message"].as_str().unwrap().len() > 3, "{uri}");
    }
}

#[tokio::test]
async fn good_input_passes() {
    let id = Uuid::now_v7();
    let reply = send(
        app(),
        Request::get(format!("/things/{id}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = send(app(), json_post("{\"name\": \"Agua\"}")).await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[tokio::test]
async fn a_body_that_is_too_large_or_not_json_keeps_its_status() {
    // Axum's default body limit is 2 MB.
    let big = format!("{{\"name\": \"{}\"}}", "a".repeat(3 * 1024 * 1024));
    let too_large = Request::post("/things")
        .header(CONTENT_TYPE, "application/json")
        .body(Body::from(big))
        .unwrap();
    let reply = send(app(), too_large).await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.body["code"], "PAYLOAD_TOO_LARGE");

    let no_type = Request::post("/things")
        .body(Body::from("{\"name\": \"Agua\"}"))
        .unwrap();
    let reply = send(app(), no_type).await;
    assert_eq!(reply.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(reply.body["code"], "UNSUPPORTED_MEDIA_TYPE");
}
