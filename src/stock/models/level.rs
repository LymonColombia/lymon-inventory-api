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
    pub par_level: Option<Decimal>,
    pub updated_at: DateTime<Utc>,
}

impl StockLevel {
    pub fn is_low(&self) -> bool {
        self.min_stock.is_some_and(|min| self.quantity <= min)
    }

    /// How much is missing to reach par. Zero when there is no par level.
    pub fn shortage(&self) -> Decimal {
        self.par_level.map_or(Decimal::ZERO, |par| {
            (par - self.quantity).max(Decimal::ZERO)
        })
    }

    pub fn set_thresholds(
        &mut self,
        min_stock: Option<Decimal>,
        par_level: Option<Decimal>,
    ) -> Result<(), DomainError> {
        let min_stock = min_stock
            .map(|v| validate::quantity(v, "Min stock"))
            .transpose()?;
        let par_level = par_level
            .map(|v| validate::quantity(v, "Par level"))
            .transpose()?;
        self.min_stock = min_stock;
        self.par_level = par_level;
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
            par_level: Some(Decimal::from(4)),
            updated_at: Utc::now(),
        };
        assert_eq!(level.shortage(), Decimal::from(3));
        level.quantity = Decimal::from(9);
        assert_eq!(level.shortage(), Decimal::ZERO);
    }
}
