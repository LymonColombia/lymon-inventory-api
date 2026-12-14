use std::collections::HashMap;

use rust_decimal::Decimal;

use lymon_inventory_api::{
    catalog::models::item::{Item, ItemKind},
    shared::{error::DomainError, ids::LocationId},
    stock::models::operation::{NewLine, NewOperation, Operation, OperationType},
};

use crate::common::fixtures::{actor, item, sale_price};

fn post(
    kind: OperationType,
    item: Item,
    from: Option<LocationId>,
    to: Option<LocationId>,
) -> Result<Operation, DomainError> {
    let line = NewLine {
        item_id: item.id,
        quantity: Decimal::ONE,
        from_location_id: from,
        to_location_id: to,
        unit_cost: None,
        reason: None,
    };
    let new = NewOperation {
        kind,
        reference: None,
        note: None,
        idempotency_key: None,
        lines: vec![line],
    };
    Operation::create(
        item.tenant_id,
        actor(),
        new,
        &HashMap::from([(item.id, item)]),
    )
}

#[test]
fn a_sale_snapshots_the_price() {
    let op = post(
        OperationType::Sale,
        item(ItemKind::Consumable, true),
        Some(LocationId::new()),
        None,
    )
    .unwrap();
    assert_eq!(op.lines[0].unit_price, Some(sale_price()));
}

#[test]
fn only_sellable_consumables_are_sold() {
    let result = post(
        OperationType::Sale,
        item(ItemKind::Consumable, false),
        Some(LocationId::new()),
        None,
    );
    assert!(result.is_err());
}

#[test]
fn assets_are_not_used_up() {
    let result = post(
        OperationType::InternalUse,
        item(ItemKind::Asset, false),
        Some(LocationId::new()),
        None,
    );
    assert!(result.is_err());
}

#[test]
fn each_type_checks_its_direction() {
    let room = LocationId::new();
    let water = || item(ItemKind::Consumable, false);
    assert!(post(OperationType::Receipt, water(), None, Some(room)).is_ok());
    assert!(post(OperationType::Receipt, water(), Some(room), None).is_err());
    assert!(post(OperationType::Transfer, water(), Some(room), Some(room)).is_err());
}

#[test]
fn an_adjustment_needs_a_reason_and_a_count_gets_one() {
    let room = Some(LocationId::new());
    let water = || item(ItemKind::Consumable, false);
    assert!(post(OperationType::Adjustment, water(), room, None).is_err());
    let count = post(OperationType::Count, water(), room, None).unwrap();
    assert_eq!(count.lines[0].reason.as_deref(), Some("count"));
}

fn inactive() -> Item {
    Item {
        is_active: false,
        ..item(ItemKind::Consumable, true)
    }
}

#[test]
fn an_inactive_item_cannot_come_in_move_or_be_sold() {
    let (room, store) = (Some(LocationId::new()), Some(LocationId::new()));
    assert!(post(OperationType::Receipt, inactive(), None, room).is_err());
    assert!(post(OperationType::Transfer, inactive(), store, room).is_err());
    assert!(post(OperationType::Sale, inactive(), room, None).is_err());
    assert!(post(OperationType::Count, inactive(), None, room).is_err());
}

#[test]
fn an_inactive_items_stock_can_still_be_cleared() {
    let room = Some(LocationId::new());
    assert!(post(OperationType::Issue, inactive(), room, None).is_ok());
    assert!(post(OperationType::InternalUse, inactive(), room, None).is_ok());
    assert!(post(OperationType::Count, inactive(), room, None).is_ok());
}
