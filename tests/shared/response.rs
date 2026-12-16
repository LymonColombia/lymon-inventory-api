use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};

use lymon_inventory_api::shared::{
    pagination::{Page, PageParams},
    response::{ApiResponse, NoContent},
};

async fn read(response: Response) -> (StatusCode, Value) {
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

#[tokio::test]
async fn ok_wraps_data_in_the_envelope() {
    let (status, body) = read(ApiResponse::ok(json!({"id": 1})).into_response()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"message": "OK", "data": {"id": 1}}));
}

#[tokio::test]
async fn created_is_201_with_its_own_message() {
    let response = ApiResponse::created("x").with_message("Category created");
    let (status, body) = read(response.into_response()).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body, json!({"message": "Category created", "data": "x"}));
}

#[tokio::test]
async fn a_list_puts_the_page_in_data() {
    let request = PageParams::default().resolve().unwrap();
    let page = Page::new(vec!["a", "b"], request, 2);
    let (_, body) = read(ApiResponse::ok(page).into_response()).await;
    assert_eq!(
        body,
        json!({
            "message": "OK",
            "data": {
                "items": ["a", "b"],
                "pagination": {"page": 1, "limit": 20, "total": 2, "totalPages": 1}
            }
        })
    );
}

#[tokio::test]
async fn no_content_has_no_body() {
    let (status, body) = read(NoContent.into_response()).await;
    assert_eq!((status, body), (StatusCode::NO_CONTENT, Value::Null));
}

#[tokio::test]
async fn data_that_cannot_serialize_is_a_500_not_a_success() {
    // JSON object keys must be strings; a tuple key fails to serialize.
    let data = std::collections::BTreeMap::from([((1, 2), 3)]);
    let (status, body) = read(ApiResponse::created(data).into_response()).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["code"], "INTERNAL_ERROR");
}
