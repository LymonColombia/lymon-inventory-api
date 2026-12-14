use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::stock_template::{StockTemplate, StockTemplateItem};
use crate::shared::ids::{ItemId, LocationId, StockTemplateId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockTemplateItemDto {
    pub item_id: ItemId,
    pub target_quantity: Decimal,
}

impl From<StockTemplateItemDto> for StockTemplateItem {
    fn from(dto: StockTemplateItemDto) -> Self {
        Self {
            item_id: dto.item_id,
            target_quantity: dto.target_quantity,
        }
    }
}

impl From<StockTemplateItem> for StockTemplateItemDto {
    fn from(item: StockTemplateItem) -> Self {
        Self {
            item_id: item.item_id,
            target_quantity: item.target_quantity,
        }
    }
}

/// `POST /v1/stock-templates`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateStockTemplateRequest {
    pub name: String,
    pub description: Option<String>,
    pub items: Vec<StockTemplateItemDto>,
}

/// `POST /v1/stock-templates/{id}/apply`: copies each target quantity to these locations.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyStockTemplateRequest {
    pub location_ids: Vec<LocationId>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StockTemplateResponse {
    pub id: StockTemplateId,
    pub name: String,
    pub description: Option<String>,
    pub items: Vec<StockTemplateItemDto>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<StockTemplate> for StockTemplateResponse {
    fn from(template: StockTemplate) -> Self {
        Self {
            id: template.id,
            name: template.name,
            description: template.description,
            items: template.items.into_iter().map(Into::into).collect(),
            created_at: template.created_at,
            updated_at: template.updated_at,
        }
    }
}
