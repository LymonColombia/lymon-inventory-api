use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use super::movement::{Movement, MovementType};
use crate::{
    catalog::models::item::Item,
    shared::{
        actor::Actor,
        error::DomainError,
        ids::{ItemId, LocationId, MovementId, OperationId, TenantId},
        text_enum::text_enum,
        validate,
    },
};

text_enum!(OperationType {
    Receipt => "RECEIPT",
    Issue => "ISSUE",
    Transfer => "TRANSFER",
    Restock => "RESTOCK",
    Adjustment => "ADJUSTMENT",
    Sale => "SALE",
    InternalUse => "INTERNAL_USE",
    Count => "COUNT",
});

impl OperationType {
    /// Every line of an operation has the same movement type.
    pub fn movement_type(self) -> MovementType {
        match self {
            Self::Receipt => MovementType::In,
            Self::Issue => MovementType::Out,
            Self::Transfer | Self::Restock => MovementType::Transfer,
            Self::Adjustment | Self::Count => MovementType::Adjustment,
            Self::Sale => MovementType::Sale,
            Self::InternalUse => MovementType::InternalUse,
        }
    }
}

/// What caused the operation, such as `reservation / 123`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub kind: String,
    pub id: String,
}

/// A posted change of stock: one header with its lines. Never edited after posting.
#[derive(Debug, Clone)]
pub struct Operation {
    pub id: OperationId,
    pub tenant_id: TenantId,
    pub kind: OperationType,
    pub reference: Option<Reference>,
    pub note: Option<String>,
    pub idempotency_key: Option<String>,
    pub actor: Actor,
    pub lines: Vec<Movement>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct NewOperation {
    pub kind: OperationType,
    pub reference: Option<Reference>,
    pub note: Option<String>,
    pub idempotency_key: Option<String>,
    pub lines: Vec<NewLine>,
}

#[derive(Debug, Clone)]
pub struct NewLine {
    pub item_id: ItemId,
    pub quantity: Decimal,
    pub from_location_id: Option<LocationId>,
    pub to_location_id: Option<LocationId>,
    pub unit_cost: Option<Decimal>,
    pub reason: Option<String>,
}

impl Operation {
    /// `items` must hold every item of the lines, already loaded for this tenant.
    pub fn create(
        tenant_id: TenantId,
        actor: Actor,
        new: NewOperation,
        items: &HashMap<ItemId, Item>,
    ) -> Result<Self, DomainError> {
        if new.lines.is_empty() {
            return Err(DomainError::rule("An operation needs at least one line"));
        }
        let movement_type = new.kind.movement_type();

        let mut lines = Vec::with_capacity(new.lines.len());
        for (index, line) in new.lines.into_iter().enumerate() {
            let fail = |message: String| DomainError::Line {
                line: index,
                message,
            };
            let item = items
                .get(&line.item_id)
                .ok_or_else(|| fail("Unknown item".into()))?;

            let reason = if new.kind == OperationType::Count {
                Some("count".to_string())
            } else {
                validate::optional(line.reason, "Reason", 500).map_err(|e| fail(e.to_string()))?
            };

            let movement = Movement {
                id: MovementId::new(),
                item_id: line.item_id,
                kind: movement_type,
                quantity: line.quantity,
                from_location_id: line.from_location_id,
                to_location_id: line.to_location_id,
                unit_cost: line.unit_cost,
                unit_price: (movement_type == MovementType::Sale)
                    .then_some(item.sale_price)
                    .flatten(),
                reason,
            };
            movement.check(item).map_err(fail)?;
            lines.push(movement);
        }

        let reference = match new.reference {
            Some(r) => Some(Reference {
                kind: validate::required(&r.kind, "Reference type", 50)?,
                id: validate::required(&r.id, "Reference id", 100)?,
            }),
            None => None,
        };

        Ok(Self {
            id: OperationId::new(),
            tenant_id,
            kind: new.kind,
            reference,
            note: validate::optional(new.note, "Note", 1000)?,
            idempotency_key: validate::optional(new.idempotency_key, "Idempotency key", 200)?,
            actor,
            lines,
            created_at: Utc::now(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        catalog::models::item::{ItemInput, ItemKind},
        shared::ids::CategoryId,
    };
    use uuid::Uuid;

    fn item(kind: ItemKind, is_sellable: bool) -> Item {
        let input = ItemInput {
            sku: "SKU".into(),
            barcode: None,
            name: "Item".into(),
            description: None,
            category_id: CategoryId::new(),
            supplier_id: None,
            kind,
            is_sellable,
            sale_price: Some(Decimal::from(5000)),
            unit: "unit".into(),
            min_stock: Decimal::ZERO,
            image_key: None,
        };
        Item::create(TenantId::new(), input).unwrap()
    }

    fn post(
        kind: OperationType,
        item: Item,
        from: Option<LocationId>,
        to: Option<LocationId>,
    ) -> Result<Operation, DomainError> {
        let line = NewLine {
            item_id: item.id,
            quantity: Decimal::ONE,
            from_location_id: from,
            to_location_id: to,
            unit_cost: None,
            reason: None,
        };
        let new = NewOperation {
            kind,
            reference: None,
            note: None,
            idempotency_key: None,
            lines: vec![line],
        };
        let actor = Actor {
            id: Uuid::now_v7(),
            email: "a@b.co".into(),
        };
        Operation::create(
            item.tenant_id,
            actor,
            new,
            &HashMap::from([(item.id, item)]),
        )
    }

    #[test]
    fn a_sale_snapshots_the_price() {
        let op = post(
            OperationType::Sale,
            item(ItemKind::Consumable, true),
            Some(LocationId::new()),
            None,
        )
        .unwrap();
        assert_eq!(op.lines[0].unit_price, Some(Decimal::from(5000)));
    }

    #[test]
    fn only_sellable_consumables_are_sold() {
        let result = post(
            OperationType::Sale,
            item(ItemKind::Consumable, false),
            Some(LocationId::new()),
            None,
        );
        assert!(result.is_err());
    }

    #[test]
    fn assets_are_not_used_up() {
        let result = post(
            OperationType::InternalUse,
            item(ItemKind::Asset, false),
            Some(LocationId::new()),
            None,
        );
        assert!(result.is_err());
    }

    #[test]
    fn each_type_checks_its_direction() {
        let room = LocationId::new();
        let water = || item(ItemKind::Consumable, false);
        assert!(post(OperationType::Receipt, water(), None, Some(room)).is_ok());
        assert!(post(OperationType::Receipt, water(), Some(room), None).is_err());
        assert!(post(OperationType::Transfer, water(), Some(room), Some(room)).is_err());
    }

    #[test]
    fn an_adjustment_needs_a_reason_and_a_count_gets_one() {
        let room = Some(LocationId::new());
        let water = || item(ItemKind::Consumable, false);
        assert!(post(OperationType::Adjustment, water(), room, None).is_err());
        let count = post(OperationType::Count, water(), room, None).unwrap();
        assert_eq!(count.lines[0].reason.as_deref(), Some("count"));
    }
}
