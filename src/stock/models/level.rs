use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use crate::shared::{
    error::DomainError,
    ids::{ItemId, LocationId, TenantId},
    validate,
};

/// How much of one item is in one location. Only operations change `quantity`.
#[derive(Debug, Clone)]
pub struct StockLevel {
    pub tenant_id: TenantId,
    pub item_id: ItemId,
    pub location_id: LocationId,
    pub quantity: Decimal,
    /// Low-stock threshold for this location alone. The item's own `min_stock`
    /// is for the tenant total; see `data-model-and-flows.md` §7.3.
    pub min_stock: Option<Decimal>,
    pub target_quantity: Option<Decimal>,
    pub updated_at: DateTime<Utc>,
}

impl StockLevel {
    pub fn is_low(&self) -> bool {
        self.min_stock.is_some_and(|min| self.quantity <= min)
    }

    /// How much is missing to reach the target quantity. Zero when there is no target.
    pub fn shortage(&self) -> Decimal {
        self.target_quantity.map_or(Decimal::ZERO, |target| {
            (target - self.quantity).max(Decimal::ZERO)
        })
    }

    pub fn set_thresholds(
        &mut self,
        min_stock: Option<Decimal>,
        target_quantity: Option<Decimal>,
    ) -> Result<(), DomainError> {
        let min_stock = min_stock
            .map(|v| validate::quantity(v, "Min stock"))
            .transpose()?;
        let target_quantity = target_quantity
            .map(|v| validate::quantity(v, "Target quantity"))
            .transpose()?;
        self.min_stock = min_stock;
        self.target_quantity = target_quantity;
        self.updated_at = Utc::now();
        Ok(())
    }
}
