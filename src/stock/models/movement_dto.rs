use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::{movement::Movement, movement_type::MovementType, operation::OperationType};
use crate::shared::ids::{ItemId, LocationId, MovementId, OperationId};

/// `GET /v1/movements`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListMovementsQuery {
    pub item_id: Option<ItemId>,
    /// Movements into or out of this location.
    pub location_id: Option<LocationId>,
    #[serde(rename = "type")]
    pub kind: Option<MovementType>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MovementResponse {
    pub id: MovementId,
    pub operation_id: OperationId,
    pub operation_type: OperationType,
    #[serde(rename = "type")]
    pub kind: MovementType,
    pub item_id: ItemId,
    pub quantity: Decimal,
    pub from_location_id: Option<LocationId>,
    pub to_location_id: Option<LocationId>,
    pub unit_cost: Option<Decimal>,
    pub unit_price: Option<Decimal>,
    pub reason: Option<String>,
    pub created_at: DateTime<Utc>,
}

impl MovementResponse {
    /// A movement row does not hold its operation's type or time, so they are passed in.
    pub fn new(
        movement: Movement,
        operation_id: OperationId,
        operation_type: OperationType,
        created_at: DateTime<Utc>,
    ) -> Self {
        Self {
            id: movement.id,
            operation_id,
            operation_type,
            kind: movement.kind,
            item_id: movement.item_id,
            quantity: movement.quantity,
            from_location_id: movement.from_location_id,
            to_location_id: movement.to_location_id,
            unit_cost: movement.unit_cost,
            unit_price: movement.unit_price,
            reason: movement.reason,
            created_at,
        }
    }
}
