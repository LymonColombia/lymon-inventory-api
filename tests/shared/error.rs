use axum::{http::StatusCode, response::IntoResponse};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use lymon_inventory_api::shared::error::{AppError, DomainError};

async fn reply(error: AppError) -> (StatusCode, Value) {
    let response = error.into_response();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn every_error_has_the_same_shape() {
    let cases = [
        (
            AppError::Unauthorized("No token".into()),
            401,
            "UNAUTHORIZED",
        ),
        (AppError::Forbidden("No".into()), 403, "FORBIDDEN"),
        (AppError::validation("Bad id"), 400, "VALIDATION_ERROR"),
        (
            AppError::Domain(DomainError::rule("Assets can't be sold")),
            400,
            "DOMAIN_RULE_VIOLATION",
        ),
        (
            AppError::not_found("ITEM_NOT_FOUND", "Item not found"),
            404,
            "ITEM_NOT_FOUND",
        ),
        (
            AppError::conflict("ITEM_SKU_TAKEN", "Taken"),
            409,
            "ITEM_SKU_TAKEN",
        ),
        (
            AppError::Unavailable("Down".into()),
            503,
            "SERVICE_UNAVAILABLE",
        ),
    ];
    for (error, status, code) in cases {
        let message = error.to_string();
        let (got_status, body) = reply(error).await;
        assert_eq!(got_status.as_u16(), status, "{code}");
        assert_eq!(
            body,
            json!({"statusCode": status, "code": code, "message": message})
        );
    }
}

#[tokio::test]
async fn a_line_error_says_which_line() {
    let (status, body) = reply(AppError::InsufficientStock { line: 2 }).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "INSUFFICIENT_STOCK");
    assert_eq!(body["details"], json!({"line": 2}));

    let rule = DomainError::Line {
        line: 1,
        message: "SALE needs only an origin".into(),
    };
    let (_, body) = reply(AppError::Domain(rule)).await;
    assert_eq!(body["details"], json!({"line": 1}));
}

#[tokio::test]
async fn a_bad_field_is_a_validation_error_not_a_rule() {
    let (status, body) = reply(AppError::Domain(DomainError::invalid("Name is required"))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "VALIDATION_ERROR");
    assert_eq!(body["message"], "Name is required");
}

#[tokio::test]
async fn an_unknown_value_is_a_validation_error() {
    let unknown = DomainError::UnknownValue {
        what: "ItemKind",
        value: "FOOD".into(),
    };
    let (status, body) = reply(AppError::Domain(unknown)).await;
    assert_eq!(
        (status, body["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("VALIDATION_ERROR"))
    );
}

#[tokio::test]
async fn an_internal_error_hides_its_cause() {
    let (status, body) = reply(AppError::Internal("password=secret in SQL".into())).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body["code"], "INTERNAL_ERROR");
    assert_eq!(body["message"], "Something went wrong");
}

async fn insert_category(pool: &PgPool, tenant: Uuid, name: &str) -> Result<(), AppError> {
    sqlx::query("INSERT INTO categories (id, tenant_id, name) VALUES ($1, $2, $3)")
        .bind(Uuid::now_v7())
        .bind(tenant)
        .bind(name)
        .execute(pool)
        .await?;
    Ok(())
}

#[sqlx::test]
async fn a_unique_violation_becomes_a_named_conflict(pool: PgPool) {
    let tenant = Uuid::now_v7();
    insert_category(&pool, tenant, "Minibar").await.unwrap();
    let error = insert_category(&pool, tenant, "minibar").await.unwrap_err();
    assert_eq!(error.status(), StatusCode::CONFLICT);
    assert_eq!(error.code(), "CATEGORY_NAME_TAKEN");
}

#[sqlx::test]
async fn a_missing_reference_is_a_conflict(pool: PgPool) {
    let error = sqlx::query(
        "INSERT INTO items (id, tenant_id, sku, name, category_id, kind, unit)
         VALUES ($1, $2, 'A', 'Agua', $3, 'CONSUMABLE', 'u')",
    )
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .bind(Uuid::now_v7())
    .execute(&pool)
    .await
    .map_err(AppError::from)
    .unwrap_err();
    assert_eq!(error.code(), "REFERENCE_CONFLICT");
}

#[sqlx::test]
async fn a_check_violation_is_a_validation_error(pool: PgPool) {
    let error = insert_category(&pool, Uuid::now_v7(), "")
        .await
        .unwrap_err();
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    assert_eq!(error.code(), "VALIDATION_ERROR");
}

#[sqlx::test]
async fn no_row_is_not_found(pool: PgPool) {
    let error = sqlx::query("SELECT 1 FROM categories WHERE id = $1")
        .bind(Uuid::now_v7())
        .fetch_one(&pool)
        .await
        .map_err(AppError::from)
        .unwrap_err();
    assert_eq!(error.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test]
async fn an_operation_used_by_two_counts_is_a_named_conflict(pool: PgPool) {
    let tenant = Uuid::now_v7();
    let location = Uuid::now_v7();
    let operation = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO locations (id, tenant_id, kind, name) VALUES ($1, $2, 'SPACE', 'Hab 201')",
    )
    .bind(location)
    .bind(tenant)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_operations (id, tenant_id, type, actor_id, actor_email)
         VALUES ($1, $2, 'COUNT', $3, 'a@b.co')",
    )
    .bind(operation)
    .bind(tenant)
    .bind(Uuid::now_v7())
    .execute(&pool)
    .await
    .unwrap();
    let post_count = || {
        sqlx::query(
            "INSERT INTO stock_counts
                 (id, tenant_id, location_id, status, operation_id, counted_by, posted_at)
             VALUES ($1, $2, $3, 'POSTED', $4, $5, now())",
        )
        .bind(Uuid::now_v7())
        .bind(tenant)
        .bind(location)
        .bind(operation)
        .bind(Uuid::now_v7())
        .execute(&pool)
    };
    post_count().await.unwrap();
    let error = AppError::from(post_count().await.unwrap_err());
    assert_eq!(error.code(), "COUNT_OPERATION_TAKEN");
}
