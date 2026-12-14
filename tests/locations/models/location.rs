use lymon_inventory_api::{
    locations::models::location::{Location, LocationInput},
    shared::ids::{LocationId, TenantId},
};

use crate::common::fixtures::location_input;

#[test]
fn uppercases_the_subtype() {
    let room = Location::create(TenantId::new(), location_input(), None).unwrap();
    assert_eq!(room.subtype.as_deref(), Some("ROOM"));
}

#[test]
fn cannot_move_under_its_own_child() {
    let mut hotel = Location::create(TenantId::new(), location_input(), None).unwrap();
    let child = LocationId::new();
    let moved = LocationInput {
        parent_id: Some(child),
        ..location_input()
    };
    assert!(hotel.update(moved, &[hotel.id]).is_err());
}

#[test]
fn the_length_limit_applies_after_uppercasing() {
    // 26 characters, 52 once "ß" becomes "SS": over the 50 the column allows.
    let input = LocationInput {
        subtype: Some("ß".repeat(26)),
        ..location_input()
    };
    assert!(Location::create(TenantId::new(), input, None).is_err());
}
