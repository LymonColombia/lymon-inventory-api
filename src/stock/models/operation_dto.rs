use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use super::{
    movement_dto::MovementResponse,
    operation::{NewLine, NewOperation, Operation, OperationType, Reference},
};
use crate::shared::{
    dto::ActorResponse,
    error::DomainError,
    ids::{ItemId, LocationId, OperationId},
};

/// `POST /v1/operations`. The `Idempotency-Key` header is passed separately.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostOperationRequest {
    #[serde(rename = "type")]
    pub kind: OperationType,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub note: Option<String>,
    pub lines: Vec<OperationLineRequest>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationLineRequest {
    pub item_id: ItemId,
    pub quantity: Decimal,
    pub from_location_id: Option<LocationId>,
    pub to_location_id: Option<LocationId>,
    pub unit_cost: Option<Decimal>,
    pub reason: Option<String>,
}

impl PostOperationRequest {
    pub fn into_new(self, idempotency_key: Option<String>) -> Result<NewOperation, DomainError> {
        let reference = match (self.reference_type, self.reference_id) {
            (Some(kind), Some(id)) => Some(Reference { kind, id }),
            (None, None) => None,
            _ => {
                return Err(DomainError::rule(
                    "referenceType and referenceId go together",
                ));
            }
        };
        let lines = self
            .lines
            .into_iter()
            .map(|line| NewLine {
                item_id: line.item_id,
                quantity: line.quantity,
                from_location_id: line.from_location_id,
                to_location_id: line.to_location_id,
                unit_cost: line.unit_cost,
                reason: line.reason,
            })
            .collect();
        Ok(NewOperation {
            kind: self.kind,
            reference,
            note: self.note,
            idempotency_key,
            lines,
        })
    }
}

/// `GET /v1/operations`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListOperationsQuery {
    #[serde(rename = "type")]
    pub kind: Option<OperationType>,
    pub reference_type: Option<String>,
    pub reference_id: Option<String>,
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
pub struct ReferenceDto {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OperationResponse {
    pub id: OperationId,
    #[serde(rename = "type")]
    pub kind: OperationType,
    pub reference: Option<ReferenceDto>,
    pub note: Option<String>,
    pub actor: ActorResponse,
    pub lines: Vec<MovementResponse>,
    /// The balances of the pairs the operation touched. Only a posted
    /// operation answers with them; the reads leave them out.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub balances: Vec<BalanceResponse>,
    pub created_at: DateTime<Utc>,
}

/// The balance of one (item, location) pair an operation touched.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BalanceResponse {
    pub item_id: ItemId,
    pub location_id: LocationId,
    pub quantity: Decimal,
}

impl From<Operation> for OperationResponse {
    fn from(operation: Operation) -> Self {
        let (id, kind, created_at) = (operation.id, operation.kind, operation.created_at);
        Self {
            id,
            kind,
            reference: operation.reference.map(|r| ReferenceDto {
                kind: r.kind,
                id: r.id,
            }),
            note: operation.note,
            actor: operation.actor.into(),
            lines: operation
                .lines
                .into_iter()
                .map(|line| MovementResponse::new(line, id, kind, created_at))
                .collect(),
            balances: Vec::new(),
            created_at,
        }
    }
}

impl OperationResponse {
    /// Sets the balances of the pairs the operation touched.
    pub fn with_balances(mut self, balances: Vec<BalanceResponse>) -> Self {
        self.balances = balances;
        self
    }
}
