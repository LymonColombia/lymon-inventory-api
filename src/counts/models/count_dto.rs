use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::count::{CountLine, CountStatus, StockCount};
use crate::shared::dto::NamedRef;
use crate::shared::ids::{CountId, ItemId, LocationId, OperationId};

/// `POST /v1/counts`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenCountRequest {
    pub location_id: LocationId,
}

/// `PUT /v1/counts/{id}/lines`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordCountLinesRequest {
    pub lines: Vec<RecordCountLine>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordCountLine {
    pub item_id: ItemId,
    pub counted_qty: Decimal,
}

/// `GET /v1/counts`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListCountsQuery {
    pub location_id: Option<LocationId>,
    pub status: Option<CountStatus>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountLineResponse {
    pub item_id: ItemId,
    pub expected_qty: Decimal,
    pub counted_qty: Option<Decimal>,
    /// `countedQty - expectedQty`, once counted.
    pub difference: Option<Decimal>,
}

impl From<CountLine> for CountLineResponse {
    fn from(line: CountLine) -> Self {
        Self {
            difference: line.counted_qty.map(|counted| counted - line.expected_qty),
            item_id: line.item_id,
            expected_qty: line.expected_qty,
            counted_qty: line.counted_qty,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountResponse {
    pub id: CountId,
    pub location_id: LocationId,
    pub status: CountStatus,
    pub operation_id: Option<OperationId>,
    pub counted_by: Uuid,
    pub created_at: DateTime<Utc>,
    pub posted_at: Option<DateTime<Utc>>,
    pub lines: Vec<CountLineResponse>,
}

impl From<StockCount> for CountResponse {
    fn from(count: StockCount) -> Self {
        Self {
            id: count.id,
            location_id: count.location_id,
            status: count.status,
            operation_id: count.operation_id,
            counted_by: count.counted_by,
            created_at: count.created_at,
            posted_at: count.posted_at,
            lines: count.lines.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PostCountResponse {
    /// The posted operation, or `None` when nothing differed.
    pub operation_id: Option<OperationId>,
    pub adjustments: Vec<CountAdjustmentResponse>,
}

/// One counted difference: the signed `counted - expected`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountAdjustmentResponse {
    pub item: NamedRef<ItemId>,
    pub delta: Decimal,
}
