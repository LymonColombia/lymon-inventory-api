use rust_decimal::Decimal;
use serde_json::json;

use lymon_inventory_api::{
    catalog::models::{
        item::{Item, ItemKind},
        item_dto::{CreateItemRequest, ItemResponse},
    },
    shared::ids::{CategoryId, TenantId},
};

fn create_body() -> serde_json::Value {
    json!({
        "sku": "AGUA-600",
        "name": "Agua 600ml",
        "categoryId": CategoryId::new(),
        "kind": "CONSUMABLE",
        "isSellable": true,
        "salePrice": "3500.00",
        "unit": "bottle"
    })
}

#[test]
fn create_reads_camel_case_and_defaults() {
    let request: CreateItemRequest = serde_json::from_value(create_body()).unwrap();
    assert_eq!(request.kind, ItemKind::Consumable);
    assert_eq!(request.min_stock, Decimal::ZERO);
    assert_eq!(request.sale_price, Some(Decimal::new(350000, 2)));
}

#[test]
fn an_unknown_kind_lists_the_allowed_ones() {
    let mut body = create_body();
    body["kind"] = json!("FOOD");
    let error = serde_json::from_value::<CreateItemRequest>(body)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("expected one of CONSUMABLE, ASSET"),
        "{error}"
    );
}

#[test]
fn response_is_camel_case_with_named_refs() {
    let request: CreateItemRequest = serde_json::from_value(create_body()).unwrap();
    let item = Item::create(TenantId::new(), request.into()).unwrap();
    let json = serde_json::to_value(ItemResponse::new(
        item,
        "Minibar".into(),
        None,
        Decimal::ZERO,
    ))
    .unwrap();
    assert_eq!(json["kind"], "CONSUMABLE");
    assert_eq!(json["category"]["name"], "Minibar");
    assert_eq!(json["isSellable"], true);
    assert!(json["supplier"].is_null());
}
