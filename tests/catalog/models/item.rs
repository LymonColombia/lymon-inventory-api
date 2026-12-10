use rust_decimal::Decimal;

use lymon_inventory_api::{
    catalog::models::item::{Item, ItemInput, ItemKind},
    shared::ids::TenantId,
};

use crate::common::fixtures::item_input;

#[test]
fn trims_and_drops_blank_values() {
    let input = ItemInput {
        sku: " AGUA-600 ".into(),
        barcode: Some("  ".into()),
        ..item_input()
    };
    let item = Item::create(TenantId::new(), input).unwrap();
    assert_eq!(item.sku, "AGUA-600");
    assert_eq!(item.barcode, None);
}

#[test]
fn an_asset_cannot_be_sellable() {
    let bad = ItemInput {
        kind: ItemKind::Asset,
        ..item_input()
    };
    assert!(Item::create(TenantId::new(), bad).is_err());
}

#[test]
fn a_sellable_item_needs_a_price() {
    let bad = ItemInput {
        sale_price: None,
        ..item_input()
    };
    assert!(Item::create(TenantId::new(), bad).is_err());
    let internal = ItemInput {
        is_sellable: false,
        sale_price: None,
        ..item_input()
    };
    assert!(Item::create(TenantId::new(), internal).is_ok());
}

#[test]
fn money_allows_two_decimals() {
    let bad = ItemInput {
        sale_price: Some(Decimal::new(1005, 3)),
        ..item_input()
    };
    assert!(Item::create(TenantId::new(), bad).is_err());
}
