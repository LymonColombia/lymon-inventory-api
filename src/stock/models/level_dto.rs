use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::level::StockLevel;
use crate::shared::{
    dto::NamedRef,
    ids::{ItemId, LocationId},
};

/// `PUT /v1/locations/{id}/targets`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTargetsRequest {
    pub lines: Vec<SetTargetLine>,
}

/// `null` or a missing value removes that threshold.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetTargetLine {
    pub item_id: ItemId,
    pub target_quantity: Option<Decimal>,
    pub min_stock: Option<Decimal>,
}

/// `GET /v1/locations/{id}/stock`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationStockQuery {
    /// Add up the stock of every location below this one.
    pub include_descendants: Option<bool>,
}

/// `GET /v1/alerts/low-stock`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LowStockQuery {
    pub location_id: Option<LocationId>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockLevelResponse {
    pub item: NamedRef<ItemId>,
    pub location: NamedRef<LocationId>,
    pub quantity: Decimal,
    pub target_quantity: Option<Decimal>,
    pub min_stock: Option<Decimal>,
    /// How much is missing to reach the target quantity.
    pub shortage: Decimal,
    pub low_stock: bool,
    pub updated_at: DateTime<Utc>,
}

impl StockLevelResponse {
    /// The repo loads the item and location names with the level.
    pub fn new(level: StockLevel, item_name: String, location_name: String) -> Self {
        Self {
            shortage: level.shortage(),
            low_stock: level.is_low(),
            item: NamedRef {
                id: level.item_id,
                name: item_name,
            },
            location: NamedRef {
                id: level.location_id,
                name: location_name,
            },
            quantity: level.quantity,
            target_quantity: level.target_quantity,
            min_stock: level.min_stock,
            updated_at: level.updated_at,
        }
    }
}
