use serde_json::json;

use lymon_inventory_api::{
    shared::ids::{ItemId, LocationId},
    stock::models::{operation::OperationType, operation_dto::PostOperationRequest},
};

fn request(reference: serde_json::Value) -> PostOperationRequest {
    let mut body = json!({
        "type": "SALE",
        "lines": [{"itemId": ItemId::new(), "quantity": "1", "fromLocationId": LocationId::new()}]
    });
    body.as_object_mut()
        .unwrap()
        .extend(reference.as_object().unwrap().clone());
    serde_json::from_value(body).unwrap()
}

#[test]
fn reads_type_and_lines() {
    let new = request(json!({"referenceType": "reservation", "referenceId": "R-1"}))
        .into_new(Some("key-1".into()))
        .unwrap();
    assert_eq!(new.kind, OperationType::Sale);
    assert_eq!(new.reference.unwrap().id, "R-1");
    assert_eq!(new.idempotency_key.as_deref(), Some("key-1"));
}

#[test]
fn reference_needs_both_fields() {
    assert!(
        request(json!({"referenceType": "reservation"}))
            .into_new(None)
            .is_err()
    );
}
