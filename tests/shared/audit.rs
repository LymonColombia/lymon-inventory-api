use serde_json::json;
use sqlx::{PgPool, Row};
use uuid::Uuid;

use lymon_inventory_api::shared::{
    audit::{self, AuditEntity, AuditEntry},
    auth::Principal,
};

use crate::common::http::{config, sign, staff_claims};

#[sqlx::test]
async fn records_who_changed_what(pool: PgPool) {
    let caller = Principal::from_token(&sign(&staff_claims()), &config()).unwrap();
    let category = Uuid::now_v7();
    let mut tx = pool.begin().await.unwrap();
    audit::record(
        &mut tx,
        &caller,
        AuditEntry {
            action: "CATEGORY_UPDATED",
            entity: AuditEntity::Category,
            entity_id: category,
            before: Some(json!({"name": "Bar"})),
            after: Some(json!({"name": "Minibar"})),
        },
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    let row = sqlx::query(
        "SELECT tenant_id, actor_id, actor_email, action, entity_type, entity_id,
                before_value, after_value
         FROM audit_log",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(row.get::<Uuid, _>("tenant_id"), caller.tenant_id.0);
    assert_eq!(row.get::<Uuid, _>("actor_id"), caller.actor.id);
    assert_eq!(row.get::<String, _>("actor_email"), "staff@lymon.co");
    assert_eq!(row.get::<String, _>("action"), "CATEGORY_UPDATED");
    assert_eq!(row.get::<String, _>("entity_type"), "CATEGORY");
    assert_eq!(row.get::<Uuid, _>("entity_id"), category);
    assert_eq!(
        row.get::<serde_json::Value, _>("after_value"),
        json!({"name": "Minibar"})
    );
}

#[sqlx::test]
async fn a_rolled_back_change_leaves_no_audit_row(pool: PgPool) {
    let caller = Principal::from_token(&sign(&staff_claims()), &config()).unwrap();
    let mut tx = pool.begin().await.unwrap();
    audit::record(
        &mut tx,
        &caller,
        AuditEntry {
            action: "ITEM_CREATED",
            entity: AuditEntity::Item,
            entity_id: Uuid::now_v7(),
            before: None,
            after: Some(json!({"sku": "A"})),
        },
    )
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM audit_log")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn changes_keep_only_the_fields_that_differ() {
    let before = json!({"name": "Bar", "description": "Drinks", "city": "X"});
    let after = json!({"name": "Minibar", "description": "Drinks", "city": null});
    assert_eq!(
        audit::changes(&before, &after),
        Some((
            json!({"name": "Bar", "city": "X"}),
            json!({"name": "Minibar", "city": null})
        ))
    );
    assert_eq!(audit::changes(&before, &before), None);
}

#[test]
fn a_snapshot_leaves_out_timestamps() {
    let entity = json!({"name": "Bar", "createdAt": "t1", "updatedAt": "t2"});
    assert_eq!(audit::snapshot(&entity), json!({"name": "Bar"}));
}
