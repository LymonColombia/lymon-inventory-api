use std::collections::BTreeSet;

use axum::{
    body::Body,
    extract::FromRequestParts,
    http::{Request, header::AUTHORIZATION},
};
use chrono::Utc;
use serde_json::{Value, json};

use lymon_inventory_api::shared::{
    auth::{Permission, Principal},
    error::AppError,
    scope::Scope,
};

use crate::common::http::{
    assignment, config, config_with, offline_pool, sign, sign_with, staff_claims, state,
};

fn principal(claims: &Value) -> Result<Principal, AppError> {
    Principal::from_token(&sign(claims), &config())
}

fn with_assignments(assignments: Vec<Value>) -> Value {
    let mut claims = staff_claims();
    claims["roleAssignments"] = Value::Array(assignments);
    claims
}

fn resources(ids: &[&str]) -> Scope {
    Scope::Resources(ids.iter().map(ToString::to_string).collect::<BTreeSet<_>>())
}

fn unauthorized(result: Result<Principal, AppError>) -> String {
    match result {
        Err(AppError::Unauthorized(message)) => message,
        other => panic!("expected 401, got {other:?}"),
    }
}

#[test]
fn reads_the_caller_from_the_token() {
    let claims = staff_claims();
    let caller = principal(&claims).unwrap();
    assert_eq!(caller.tenant_id.0.to_string(), claims["tenantId"]);
    assert_eq!(caller.actor.id.to_string(), claims["userId"]);
    assert_eq!(caller.actor.email, "staff@lymon.co");
    assert!(!caller.is_owner);
}

#[test]
fn an_owner_holds_every_permission_tenant_wide() {
    let mut claims = staff_claims();
    claims["isOwner"] = json!(true);
    let owner = principal(&claims).unwrap();
    for permission in [Permission::View, Permission::Manage, Permission::Move] {
        assert_eq!(owner.require(permission).unwrap(), &Scope::Tenant);
    }
}

#[test]
fn a_role_grants_its_permissions_in_its_scope() {
    let claims = with_assignments(vec![assignment(
        &["INVENTORY_MANAGE", "RESERVATION_VIEW"],
        json!({"type": "PROPERTY", "resourceIds": ["h1"]}),
    )]);
    let staff = principal(&claims).unwrap();
    assert_eq!(
        staff.require(Permission::Manage).unwrap(),
        &resources(&["h1"])
    );
    // Managing includes viewing.
    assert_eq!(
        staff.require(Permission::View).unwrap(),
        &resources(&["h1"])
    );
    assert!(matches!(
        staff.require(Permission::Move),
        Err(AppError::Forbidden(_))
    ));
}

#[test]
fn two_roles_add_up() {
    let claims = with_assignments(vec![
        assignment(
            &["INVENTORY_VIEW"],
            json!({"type": "PROPERTY", "resourceIds": ["h1"]}),
        ),
        assignment(
            &["INVENTORY_VIEW", "INVENTORY_MOVEMENT_CREATE"],
            json!({"type": "UNIT", "resourceIds": ["r2"]}),
        ),
    ]);
    let staff = principal(&claims).unwrap();
    assert_eq!(
        staff.require(Permission::View).unwrap(),
        &resources(&["h1", "r2"])
    );
    assert_eq!(
        staff.require(Permission::Move).unwrap(),
        &resources(&["r2"])
    );
}

#[test]
fn a_tenant_role_reaches_every_location() {
    let claims = with_assignments(vec![
        assignment(&["INVENTORY_VIEW"], json!({"type": "TENANT"})),
        assignment(
            &["INVENTORY_VIEW"],
            json!({"type": "PROPERTY", "resourceIds": ["h1"]}),
        ),
    ]);
    let staff = principal(&claims).unwrap();
    assert!(staff.require(Permission::View).unwrap().is_tenant_wide());
}

#[test]
fn an_unknown_scope_type_grants_nothing() {
    let claims = with_assignments(vec![assignment(
        &["INVENTORY_VIEW"],
        json!({"type": "REGION", "resourceIds": ["x"]}),
    )]);
    assert!(!principal(&claims).unwrap().can(Permission::View));
}

#[test]
fn property_permissions_count_only_in_legacy_mode() {
    let claims = with_assignments(vec![assignment(
        &["PROPERTY_EDIT"],
        json!({"type": "TENANT"}),
    )]);
    let token = sign(&claims);
    let strict = Principal::from_token(&token, &config_with(false)).unwrap();
    assert!(!strict.can(Permission::View));
    let legacy = Principal::from_token(&token, &config_with(true)).unwrap();
    for permission in [Permission::View, Permission::Manage, Permission::Move] {
        assert!(legacy.can(permission), "{permission:?}");
    }
}

#[test]
fn rejects_bad_tokens() {
    let claims = staff_claims();
    let message = unauthorized(Principal::from_token(
        &sign_with(&claims, "other"),
        &config(),
    ));
    assert_eq!(message, "Invalid or expired token");

    let mut expired = staff_claims();
    let past = Utc::now().timestamp() - 3600;
    expired["iat"] = json!(past - 900);
    expired["exp"] = json!(past);
    unauthorized(principal(&expired));

    assert_eq!(
        unauthorized(Principal::from_token("not-a-jwt", &config())),
        "Invalid or expired token"
    );
}

#[test]
fn rejects_refresh_tokens() {
    let mut refresh = staff_claims();
    let now = Utc::now().timestamp();
    refresh["iat"] = json!(now);
    refresh["exp"] = json!(now + 7 * 24 * 3600);
    assert_eq!(
        unauthorized(principal(&refresh)),
        "Refresh tokens can't be used here"
    );
}

#[test]
fn rejects_guest_tokens() {
    let now = Utc::now().timestamp();
    let guest = json!({
        "type": "guest",
        "guestAccountId": "g1",
        "email": "guest@mail.com",
        "emailVerified": true,
        "iat": now,
        "exp": now + 900,
    });
    assert_eq!(
        unauthorized(principal(&guest)),
        "Guest tokens can't use the inventory API"
    );
}

async fn extract(authorization: Option<&str>) -> Result<Principal, AppError> {
    let mut request = Request::get("/v1/items");
    if let Some(value) = authorization {
        request = request.header(AUTHORIZATION, value);
    }
    let (mut parts, _) = request.body(Body::empty()).unwrap().into_parts();
    Principal::from_request_parts(&mut parts, &state(offline_pool())).await
}

#[tokio::test]
async fn the_extractor_reads_a_bearer_token() {
    let token = sign(&staff_claims());
    assert!(extract(Some(&format!("Bearer {token}"))).await.is_ok());
    for header in [None, Some("Basic abc"), Some("Bearer ")] {
        assert_eq!(
            unauthorized(extract(header).await),
            "Missing bearer token",
            "{header:?}"
        );
    }
}

#[tokio::test]
async fn the_scheme_name_is_case_insensitive() {
    let token = sign(&staff_claims());
    for scheme in ["bearer", "BEARER", "Bearer"] {
        assert!(
            extract(Some(&format!("{scheme} {token}"))).await.is_ok(),
            "{scheme}"
        );
    }
}

#[test]
fn an_expired_token_gets_no_grace_period() {
    let mut claims = staff_claims();
    let now = Utc::now().timestamp();
    claims["iat"] = json!(now - 900);
    claims["exp"] = json!(now - 10);
    assert_eq!(unauthorized(principal(&claims)), "Invalid or expired token");
}
