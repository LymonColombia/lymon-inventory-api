//! Valid inputs and entities to start a test from. A test changes only the
//! fields it is about, with struct update syntax:
//! `ItemInput { kind: ItemKind::Asset, ..item_input() }`.

use rust_decimal::Decimal;
use uuid::Uuid;

use lymon_inventory_api::{
    catalog::models::item::{Item, ItemInput, ItemKind},
    locations::models::location::{LocationInput, LocationKind},
    shared::{
        actor::Actor,
        ids::{CategoryId, TenantId},
    },
};

/// Sale price of [`item_input`]: 3500.00.
pub fn sale_price() -> Decimal {
    Decimal::new(350000, 2)
}

/// A sellable consumable, priced at [`sale_price`].
pub fn item_input() -> ItemInput {
    ItemInput {
        sku: "AGUA-600".into(),
        barcode: None,
        name: "Agua 600ml".into(),
        description: None,
        category_id: CategoryId::new(),
        supplier_id: None,
        kind: ItemKind::Consumable,
        is_sellable: true,
        sale_price: Some(sale_price()),
        unit: "bottle".into(),
        min_stock: Decimal::ZERO,
        image_key: None,
    }
}

/// An item of the given kind, created from [`item_input`].
pub fn item(kind: ItemKind, is_sellable: bool) -> Item {
    let input = ItemInput {
        kind,
        is_sellable,
        ..item_input()
    };
    Item::create(TenantId::new(), input).expect("fixture item is valid")
}

/// A room at the top of the tree.
pub fn location_input() -> LocationInput {
    LocationInput {
        parent_id: None,
        kind: LocationKind::Space,
        subtype: Some("room".into()),
        name: "Hab 201".into(),
        code: None,
        restock_from_location_id: None,
    }
}

pub fn actor() -> Actor {
    Actor {
        id: Uuid::now_v7(),
        email: "staff@lymon.co".into(),
    }
}
