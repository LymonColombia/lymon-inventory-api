use rust_decimal::Decimal;

use lymon_inventory_api::{
    locations::models::stock_template::{StockTemplate, StockTemplateItem},
    shared::{
        error::DomainError,
        ids::{ItemId, TenantId},
    },
};

#[test]
fn rejects_a_repeated_item() {
    let towel = StockTemplateItem {
        item_id: ItemId::new(),
        target_quantity: Decimal::ONE,
    };
    let result = StockTemplate::create(TenantId::new(), "Kit", None, vec![towel.clone(), towel]);
    assert!(matches!(result, Err(DomainError::Line { line: 1, .. })));
}
