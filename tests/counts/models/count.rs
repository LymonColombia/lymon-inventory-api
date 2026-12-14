use rust_decimal::Decimal;
use uuid::Uuid;

use lymon_inventory_api::{
    counts::models::count::StockCount,
    shared::ids::{ItemId, LocationId, TenantId},
};

fn open(room: LocationId, expected: impl IntoIterator<Item = (ItemId, Decimal)>) -> StockCount {
    StockCount::open(TenantId::new(), room, Uuid::now_v7(), expected)
}

#[test]
fn differences_become_one_sided_lines() {
    let (towel, soap, remote) = (ItemId::new(), ItemId::new(), ItemId::new());
    let room = LocationId::new();
    let mut count = open(room, [(towel, Decimal::from(2)), (remote, Decimal::ONE)]);
    count.record(towel, Decimal::ONE, Decimal::from(2)).unwrap();
    count.record(soap, Decimal::from(3), Decimal::ZERO).unwrap();

    let lines = count.adjustment_lines();
    assert_eq!(lines.len(), 2); // the remote was not counted
    assert_eq!(
        (
            lines[0].quantity,
            lines[0].from_location_id,
            lines[0].to_location_id
        ),
        (Decimal::ONE, Some(room), None)
    );
    assert_eq!(
        (
            lines[1].quantity,
            lines[1].from_location_id,
            lines[1].to_location_id
        ),
        (Decimal::from(3), None, Some(room))
    );
}

#[test]
fn a_sale_before_counting_is_not_taken_off_twice() {
    // 5 towels when the count opens, 3 sold, then 2 found on the shelf.
    let towel = ItemId::new();
    let mut count = open(LocationId::new(), [(towel, Decimal::from(5))]);
    count
        .record(towel, Decimal::from(2), Decimal::from(2))
        .unwrap();
    assert!(count.adjustment_lines().is_empty());
}

#[test]
fn the_difference_is_measured_when_the_line_is_counted() {
    // 5 towels when the count opens, 1 sold, then 3 found: one went missing.
    let towel = ItemId::new();
    let mut count = open(LocationId::new(), [(towel, Decimal::from(5))]);
    count
        .record(towel, Decimal::from(3), Decimal::from(4))
        .unwrap();
    assert_eq!(count.lines[0].expected_qty, Decimal::from(4));
    let lines = count.adjustment_lines();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].quantity, Decimal::ONE);
    assert!(lines[0].from_location_id.is_some());
}

#[test]
fn a_posted_count_cannot_change() {
    let mut count = open(LocationId::new(), []);
    count.mark_posted(None).unwrap();
    assert!(
        count
            .record(ItemId::new(), Decimal::ONE, Decimal::ZERO)
            .is_err()
    );
    assert!(count.cancel().is_err());
}
