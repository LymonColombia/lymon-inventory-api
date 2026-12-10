use rust_decimal::Decimal;
use uuid::Uuid;

use lymon_inventory_api::{
    counts::models::count::StockCount,
    shared::ids::{ItemId, LocationId, TenantId},
};

#[test]
fn differences_become_one_sided_lines() {
    let (towel, soap, remote) = (ItemId::new(), ItemId::new(), ItemId::new());
    let room = LocationId::new();
    let expected = [(towel, Decimal::from(2)), (remote, Decimal::ONE)];
    let mut count = StockCount::open(TenantId::new(), room, Uuid::now_v7(), expected);
    count.record(towel, Decimal::ONE).unwrap();
    count.record(soap, Decimal::from(3)).unwrap();

    let lines = count.adjustment_lines();
    assert_eq!(lines.len(), 2); // the remote was not counted
    assert_eq!(
        (lines[0].from_location_id, lines[0].to_location_id),
        (Some(room), None)
    );
    assert_eq!(
        (lines[1].from_location_id, lines[1].to_location_id),
        (None, Some(room))
    );
}

#[test]
fn a_posted_count_cannot_change() {
    let mut count = StockCount::open(TenantId::new(), LocationId::new(), Uuid::now_v7(), []);
    count.mark_posted(None).unwrap();
    assert!(count.record(ItemId::new(), Decimal::ONE).is_err());
    assert!(count.cancel().is_err());
}
