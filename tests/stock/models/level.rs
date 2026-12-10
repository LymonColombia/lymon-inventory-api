use chrono::Utc;
use rust_decimal::Decimal;

use lymon_inventory_api::{
    shared::ids::{ItemId, LocationId, TenantId},
    stock::models::level::StockLevel,
};

#[test]
fn shortage_never_goes_below_zero() {
    let mut level = StockLevel {
        tenant_id: TenantId::new(),
        item_id: ItemId::new(),
        location_id: LocationId::new(),
        quantity: Decimal::from(1),
        min_stock: None,
        target_quantity: Some(Decimal::from(4)),
        updated_at: Utc::now(),
    };
    assert_eq!(level.shortage(), Decimal::from(3));
    level.quantity = Decimal::from(9);
    assert_eq!(level.shortage(), Decimal::ZERO);
}
