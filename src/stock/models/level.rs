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

#[cfg(test)]
mod tests {
    use super::*;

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
}
