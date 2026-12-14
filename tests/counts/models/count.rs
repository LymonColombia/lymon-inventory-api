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
    count
        .record(towel, Decimal::ONE, Decimal::from(2), "c1")
        .unwrap();
    count
        .record(soap, Decimal::from(3), Decimal::ZERO, "c1")
        .unwrap();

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
        .record(towel, Decimal::from(2), Decimal::from(2), "c1")
        .unwrap();
    assert!(count.adjustment_lines().is_empty());
}

#[test]
fn the_difference_is_measured_when_the_line_is_counted() {
    // 5 towels when the count opens, 1 sold, then 3 found: one went missing.
    let towel = ItemId::new();
    let mut count = open(LocationId::new(), [(towel, Decimal::from(5))]);
    count
        .record(towel, Decimal::from(3), Decimal::from(4), "c1")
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
            .record(ItemId::new(), Decimal::ONE, Decimal::ZERO, "c1")
            .is_err()
    );
    assert!(count.cancel().is_err());
}

#[test]
fn a_retry_keeps_the_first_baseline() {
    // 4 counted against 5 (−1), then 1 sold (on hand 4), then the same request
    // is retried. The −1 must survive, so posting leaves 3.
    let towel = ItemId::new();
    let mut count = open(LocationId::new(), [(towel, Decimal::from(5))]);
    count
        .record(towel, Decimal::from(4), Decimal::from(5), "c1")
        .unwrap();
    count
        .record(towel, Decimal::from(4), Decimal::from(4), "c1")
        .unwrap();
    assert_eq!(count.lines[0].expected_qty, Decimal::from(5));
    assert_eq!(count.adjustment_lines()[0].quantity, Decimal::ONE);
}

#[test]
fn a_new_key_is_a_new_count() {
    // 8 counted against 10, then 5 received, then counted again: 13 on the shelf.
    let towel = ItemId::new();
    let mut count = open(LocationId::new(), [(towel, Decimal::from(10))]);
    count
        .record(towel, Decimal::from(8), Decimal::from(10), "c1")
        .unwrap();
    count
        .record(towel, Decimal::from(13), Decimal::from(15), "c2")
        .unwrap();
    let line = &count.lines[0];
    assert_eq!(
        (
            line.counted_qty,
            line.expected_qty,
            line.request_key.as_deref()
        ),
        (Some(Decimal::from(13)), Decimal::from(15), Some("c2"))
    );
    assert_eq!(count.adjustment_lines()[0].quantity, Decimal::from(2));
}

#[test]
fn a_count_needs_a_request_key() {
    let mut count = open(LocationId::new(), []);
    assert!(
        count
            .record(ItemId::new(), Decimal::ONE, Decimal::ZERO, "  ")
            .is_err()
    );
}
