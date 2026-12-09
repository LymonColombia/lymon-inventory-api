use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::item::{Item, ItemInput, ItemKind};
use crate::shared::{
    dto::{NamedRef, double_option, patched},
    ids::{CategoryId, ItemId, SupplierId},
};

/// `POST /v1/items`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateItemRequest {
    pub sku: String,
    pub barcode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub category_id: CategoryId,
    pub supplier_id: Option<SupplierId>,
    pub kind: ItemKind,
    #[serde(default)]
    pub is_sellable: bool,
    pub sale_price: Option<Decimal>,
    pub unit: String,
    #[serde(default)]
    pub min_stock: Decimal,
    pub image_key: Option<String>,
}

impl From<CreateItemRequest> for ItemInput {
    fn from(request: CreateItemRequest) -> Self {
        Self {
            sku: request.sku,
            barcode: request.barcode,
            name: request.name,
            description: request.description,
            category_id: request.category_id,
            supplier_id: request.supplier_id,
            kind: request.kind,
            is_sellable: request.is_sellable,
            sale_price: request.sale_price,
            unit: request.unit,
            min_stock: request.min_stock,
            image_key: request.image_key,
        }
    }
}

/// `PATCH /v1/items/{id}`. Missing fields keep their value; `null` clears a nullable one.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateItemRequest {
    pub sku: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub barcode: Option<Option<String>>,
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub description: Option<Option<String>>,
    pub category_id: Option<CategoryId>,
    #[serde(default, deserialize_with = "double_option")]
    pub supplier_id: Option<Option<SupplierId>>,
    pub kind: Option<ItemKind>,
    pub is_sellable: Option<bool>,
    #[serde(default, deserialize_with = "double_option")]
    pub sale_price: Option<Option<Decimal>>,
    pub unit: Option<String>,
    pub min_stock: Option<Decimal>,
    #[serde(default, deserialize_with = "double_option")]
    pub image_key: Option<Option<String>>,
    /// Applied by the service on its own; not part of [`ItemInput`].
    pub is_active: Option<bool>,
}

impl UpdateItemRequest {
    pub fn merge(self, current: &Item) -> ItemInput {
        ItemInput {
            sku: self.sku.unwrap_or_else(|| current.sku.clone()),
            barcode: patched(self.barcode, &current.barcode),
            name: self.name.unwrap_or_else(|| current.name.clone()),
            description: patched(self.description, &current.description),
            category_id: self.category_id.unwrap_or(current.category_id),
            supplier_id: patched(self.supplier_id, &current.supplier_id),
            kind: self.kind.unwrap_or(current.kind),
            is_sellable: self.is_sellable.unwrap_or(current.is_sellable),
            sale_price: patched(self.sale_price, &current.sale_price),
            unit: self.unit.unwrap_or_else(|| current.unit.clone()),
            min_stock: self.min_stock.unwrap_or(current.min_stock),
            image_key: patched(self.image_key, &current.image_key),
        }
    }
}

/// `GET /v1/items`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListItemsQuery {
    /// Matches name, SKU or barcode.
    pub q: Option<String>,
    pub category_id: Option<CategoryId>,
    pub supplier_id: Option<SupplierId>,
    pub kind: Option<ItemKind>,
    pub sellable: Option<bool>,
    pub active: Option<bool>,
    /// Only items whose tenant total is at or below `minStock`.
    pub low_stock: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemResponse {
    pub id: ItemId,
    pub sku: String,
    pub barcode: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub category: NamedRef<CategoryId>,
    pub supplier: Option<NamedRef<SupplierId>>,
    pub kind: ItemKind,
    pub is_sellable: bool,
    pub sale_price: Option<Decimal>,
    pub unit: String,
    pub min_stock: Decimal,
    pub image_key: Option<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl ItemResponse {
    /// The repo loads the category and supplier names with the item.
    pub fn new(item: Item, category_name: String, supplier_name: Option<String>) -> Self {
        Self {
            id: item.id,
            sku: item.sku,
            barcode: item.barcode,
            name: item.name,
            description: item.description,
            category: NamedRef {
                id: item.category_id,
                name: category_name,
            },
            supplier: item
                .supplier_id
                .zip(supplier_name)
                .map(|(id, name)| NamedRef { id, name }),
            kind: item.kind,
            is_sellable: item.is_sellable,
            sale_price: item.sale_price,
            unit: item.unit,
            min_stock: item.min_stock,
            image_key: item.image_key,
            is_active: item.is_active,
            created_at: item.created_at,
            updated_at: item.updated_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::ids::TenantId;
    use serde_json::json;

    fn create_body() -> serde_json::Value {
        json!({
            "sku": "AGUA-600",
            "name": "Agua 600ml",
            "categoryId": CategoryId::new(),
            "kind": "CONSUMABLE",
            "isSellable": true,
            "salePrice": "3500.00",
            "unit": "bottle"
        })
    }

    #[test]
    fn create_reads_camel_case_and_defaults() {
        let request: CreateItemRequest = serde_json::from_value(create_body()).unwrap();
        assert_eq!(request.kind, ItemKind::Consumable);
        assert_eq!(request.min_stock, Decimal::ZERO);
        assert_eq!(request.sale_price, Some(Decimal::new(350000, 2)));
    }

    #[test]
    fn an_unknown_kind_lists_the_allowed_ones() {
        let mut body = create_body();
        body["kind"] = json!("FOOD");
        let error = serde_json::from_value::<CreateItemRequest>(body)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("expected one of CONSUMABLE, ASSET"),
            "{error}"
        );
    }

    #[test]
    fn response_is_camel_case_with_named_refs() {
        let request: CreateItemRequest = serde_json::from_value(create_body()).unwrap();
        let item = Item::create(TenantId::new(), request.into()).unwrap();
        let json = serde_json::to_value(ItemResponse::new(item, "Minibar".into(), None)).unwrap();
        assert_eq!(json["kind"], "CONSUMABLE");
        assert_eq!(json["category"]["name"], "Minibar");
        assert_eq!(json["isSellable"], true);
        assert!(json["supplier"].is_null());
    }
}
