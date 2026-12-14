use rust_decimal::Decimal;

use super::movement_type::MovementType;
use crate::{
    catalog::models::item::{Item, ItemKind},
    shared::{
        ids::{ItemId, LocationId, MovementId},
        validate,
    },
};

/// One line of an operation. `quantity` is always positive; direction comes from `from` / `to`.
#[derive(Debug, Clone)]
pub struct Movement {
    pub id: MovementId,
    pub item_id: ItemId,
    pub kind: MovementType,
    pub quantity: Decimal,
    pub from_location_id: Option<LocationId>,
    pub to_location_id: Option<LocationId>,
    pub unit_cost: Option<Decimal>,
    /// Copied from the item when the line is a SALE.
    pub unit_price: Option<Decimal>,
    pub reason: Option<String>,
}

impl Movement {
    /// Checks one line against its type and item. The message is wrapped with the line number by the caller.
    pub(super) fn check(&self, item: &Item) -> Result<(), String> {
        validate::positive_quantity(self.quantity, "Quantity").map_err(|e| e.to_string())?;
        if let Some(cost) = self.unit_cost {
            validate::money(cost, "Unit cost").map_err(|e| e.to_string())?;
        }

        let (from, to) = (self.from_location_id, self.to_location_id);
        let direction = match self.kind {
            MovementType::In => (from.is_none() && to.is_some(), "needs only a destination"),
            MovementType::Out | MovementType::Sale | MovementType::InternalUse => {
                (from.is_some() && to.is_none(), "needs only an origin")
            }
            MovementType::Transfer => (
                from.is_some() && to.is_some() && from != to,
                "needs a different origin and destination",
            ),
            MovementType::Adjustment => {
                (from.is_some() != to.is_some(), "needs exactly one location")
            }
        };
        if !direction.0 {
            return Err(format!("{} {}", self.kind.as_str(), direction.1));
        }

        if self.kind == MovementType::Adjustment && self.reason.is_none() {
            return Err("ADJUSTMENT requires a reason".into());
        }
        if self.kind == MovementType::Sale
            && !(item.kind == ItemKind::Consumable && item.is_sellable)
        {
            return Err("Only sellable consumables can be sold".into());
        }
        if self.kind == MovementType::InternalUse && item.kind != ItemKind::Consumable {
            return Err("Only consumables can be used internally".into());
        }
        if !item.is_active && !self.clears_stock() {
            return Err(
                "The item is inactive: its stock can only be issued, used up or adjusted down"
                    .into(),
            );
        }
        Ok(())
    }

    /// Takes stock out without selling it. An inactive item allows only these,
    /// so what is left on the shelves can still be cleared and counted.
    fn clears_stock(&self) -> bool {
        match self.kind {
            MovementType::Out | MovementType::InternalUse => true,
            MovementType::Adjustment => self.to_location_id.is_none(),
            MovementType::In | MovementType::Transfer | MovementType::Sale => false,
        }
    }
}
