use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use crate::shared::{
    error::DomainError,
    ids::{CategoryId, ItemId, SupplierId, TenantId},
    text_enum::text_enum,
    validate,
};

// CONSUMABLE is used up (water, shampoo). ASSET stays (TV, hairdryer).
text_enum!(ItemKind {
    Consumable => "CONSUMABLE",
    Asset => "ASSET",
});

#[derive(Debug, Clone)]
pub struct Item {
    pub id: ItemId,
    pub tenant_id: TenantId,
    pub sku: String,
    pub barcode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub category_id: CategoryId,
    pub supplier_id: Option<SupplierId>,
    pub kind: ItemKind,
    pub is_sellable: bool,
    pub sale_price: Option<Decimal>,
    pub unit: String,
    /// Low-stock threshold for the tenant total.
    pub min_stock: Decimal,
    pub image_key: Option<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct ItemInput {
    pub sku: String,
    pub barcode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub category_id: CategoryId,
    pub supplier_id: Option<SupplierId>,
    pub kind: ItemKind,
    pub is_sellable: bool,
    pub sale_price: Option<Decimal>,
    pub unit: String,
    pub min_stock: Decimal,
    pub image_key: Option<String>,
}

impl ItemInput {
    fn normalized(self) -> Result<Self, DomainError> {
        if self.is_sellable && self.kind == ItemKind::Asset {
            return Err(DomainError::rule("An ASSET cannot be sellable"));
        }
        if self.is_sellable && self.sale_price.is_none() {
            return Err(DomainError::rule("A sellable item needs a sale price"));
        }
        Ok(Self {
            sku: validate::required(&self.sku, "SKU", 64)?,
            barcode: validate::optional(self.barcode, "Barcode", 64)?,
            name: validate::required(&self.name, "Name", 200)?,
            description: validate::optional(self.description, "Description", 2000)?,
            sale_price: self
                .sale_price
                .map(|p| validate::money(p, "Sale price"))
                .transpose()?,
            unit: validate::required(&self.unit, "Unit", 30)?,
            min_stock: validate::quantity(self.min_stock, "Min stock")?,
            image_key: validate::optional(self.image_key, "Image key", 500)?,
            ..self
        })
    }
}

impl Item {
    pub fn create(tenant_id: TenantId, input: ItemInput) -> Result<Self, DomainError> {
        let input = input.normalized()?;
        let now = Utc::now();
        Ok(Self {
            id: ItemId::new(),
            tenant_id,
            sku: input.sku,
            barcode: input.barcode,
            name: input.name,
            description: input.description,
            category_id: input.category_id,
            supplier_id: input.supplier_id,
            kind: input.kind,
            is_sellable: input.is_sellable,
            sale_price: input.sale_price,
            unit: input.unit,
            min_stock: input.min_stock,
            image_key: input.image_key,
            is_active: true,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(&mut self, input: ItemInput) -> Result<(), DomainError> {
        let input = input.normalized()?;
        self.sku = input.sku;
        self.barcode = input.barcode;
        self.name = input.name;
        self.description = input.description;
        self.category_id = input.category_id;
        self.supplier_id = input.supplier_id;
        self.kind = input.kind;
        self.is_sellable = input.is_sellable;
        self.sale_price = input.sale_price;
        self.unit = input.unit;
        self.min_stock = input.min_stock;
        self.image_key = input.image_key;
        self.updated_at = Utc::now();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> ItemInput {
        ItemInput {
            sku: " AGUA-600 ".into(),
            barcode: Some("  ".into()),
            name: "Agua".into(),
            description: None,
            category_id: CategoryId::new(),
            supplier_id: None,
            kind: ItemKind::Consumable,
            is_sellable: true,
            sale_price: Some(Decimal::new(350000, 2)),
            unit: "unit".into(),
            min_stock: Decimal::ZERO,
            image_key: None,
        }
    }

    #[test]
    fn trims_and_drops_blank_values() {
        let item = Item::create(TenantId::new(), input()).unwrap();
        assert_eq!(item.sku, "AGUA-600");
        assert_eq!(item.barcode, None);
    }

    #[test]
    fn an_asset_cannot_be_sellable() {
        let bad = ItemInput {
            kind: ItemKind::Asset,
            ..input()
        };
        assert!(Item::create(TenantId::new(), bad).is_err());
    }

    #[test]
    fn a_sellable_item_needs_a_price() {
        let bad = ItemInput {
            sale_price: None,
            ..input()
        };
        assert!(Item::create(TenantId::new(), bad).is_err());
        let internal = ItemInput {
            is_sellable: false,
            sale_price: None,
            ..input()
        };
        assert!(Item::create(TenantId::new(), internal).is_ok());
    }

    #[test]
    fn money_allows_two_decimals() {
        let bad = ItemInput {
            sale_price: Some(Decimal::new(1005, 3)),
            ..input()
        };
        assert!(Item::create(TenantId::new(), bad).is_err());
    }
}
