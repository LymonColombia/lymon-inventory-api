//! Restock has no stored model of its own: it builds a RESTOCK operation.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::operation_dto::OperationResponse;
use crate::shared::{
    dto::NamedRef,
    ids::{ItemId, LocationId},
};

/// `POST /v1/locations/{id}/restock`. Without a source, the location's
/// `restockFromLocationId` is used, then its parent.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestockRequest {
    pub source_location_id: Option<LocationId>,
}

/// One item of `GET /v1/locations/{id}/restock-preview`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestockLine {
    pub item: NamedRef<ItemId>,
    pub quantity: Decimal,
    pub target_quantity: Decimal,
    /// `targetQuantity - quantity`.
    pub shortage: Decimal,
    /// What the source holds.
    pub available: Decimal,
    /// What will move: the shortage, or less if the source runs out.
    pub to_move: Decimal,
}

impl RestockLine {
    /// What the source can't cover.
    pub fn missing(&self) -> Decimal {
        self.shortage - self.to_move
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestockPreviewResponse {
    pub location: NamedRef<LocationId>,
    pub source: NamedRef<LocationId>,
    pub lines: Vec<RestockLine>,
}

/// `operation` is `None` when nothing could move.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestockResponse {
    pub operation: Option<OperationResponse>,
    pub lines: Vec<RestockLine>,
}
