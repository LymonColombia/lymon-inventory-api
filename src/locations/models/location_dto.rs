use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::location::{ExternalRef, Location, LocationInput, LocationKind};
use crate::shared::{
    dto::{double_option, patched},
    error::DomainError,
    ids::LocationId,
};

/// `{source, type, id}`, e.g. `{"source": "lyhost", "type": "hotel_room", "id": "204"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalRefDto {
    pub source: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
}

impl From<ExternalRef> for ExternalRefDto {
    fn from(external: ExternalRef) -> Self {
        Self {
            source: external.source,
            kind: external.kind,
            id: external.id,
        }
    }
}

impl TryFrom<ExternalRefDto> for ExternalRef {
    type Error = DomainError;
    fn try_from(dto: ExternalRefDto) -> Result<Self, DomainError> {
        ExternalRef::new(&dto.source, &dto.kind, &dto.id)
    }
}

/// `POST /v1/locations`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateLocationRequest {
    pub parent_id: Option<LocationId>,
    pub kind: LocationKind,
    pub subtype: Option<String>,
    pub name: String,
    pub code: Option<String>,
    pub restock_from_location_id: Option<LocationId>,
}

impl From<CreateLocationRequest> for LocationInput {
    fn from(request: CreateLocationRequest) -> Self {
        Self {
            parent_id: request.parent_id,
            kind: request.kind,
            subtype: request.subtype,
            name: request.name,
            code: request.code,
            restock_from_location_id: request.restock_from_location_id,
        }
    }
}

/// `PATCH /v1/locations/{id}`. Missing fields keep their value; `null` clears a nullable one.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLocationRequest {
    #[serde(default, deserialize_with = "double_option")]
    pub parent_id: Option<Option<LocationId>>,
    pub kind: Option<LocationKind>,
    #[serde(default, deserialize_with = "double_option")]
    pub subtype: Option<Option<String>>,
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub code: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    pub restock_from_location_id: Option<Option<LocationId>>,
    /// Applied by the service on its own; not part of [`LocationInput`].
    pub is_active: Option<bool>,
}

impl UpdateLocationRequest {
    pub fn merge(self, current: &Location) -> LocationInput {
        LocationInput {
            parent_id: patched(self.parent_id, &current.parent_id),
            kind: self.kind.unwrap_or(current.kind),
            subtype: patched(self.subtype, &current.subtype),
            name: self.name.unwrap_or_else(|| current.name.clone()),
            code: patched(self.code, &current.code),
            restock_from_location_id: patched(
                self.restock_from_location_id,
                &current.restock_from_location_id,
            ),
        }
    }
}

/// `PUT /v1/locations/by-ref/{source}/{type}/{externalId}`. The ref comes from the path.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpsertLocationByRefRequest {
    pub kind: LocationKind,
    pub subtype: Option<String>,
    pub name: String,
    pub code: Option<String>,
    /// Parent by id, or by its LyHost ref (e.g. the hotel of a room). Not both.
    pub parent_id: Option<LocationId>,
    pub parent_ref: Option<ExternalRefDto>,
    pub restock_from_location_id: Option<LocationId>,
}

impl UpsertLocationByRefRequest {
    /// `parent_id` is the request's, or the one the service found for `parent_ref`.
    pub fn into_input(self, parent_id: Option<LocationId>) -> LocationInput {
        LocationInput {
            parent_id,
            kind: self.kind,
            subtype: self.subtype,
            name: self.name,
            code: self.code,
            restock_from_location_id: self.restock_from_location_id,
        }
    }
}

/// `GET /v1/locations`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListLocationsQuery {
    pub parent_id: Option<LocationId>,
    pub kind: Option<LocationKind>,
    /// Matches name or code.
    pub q: Option<String>,
    /// Return the whole nested tree, unpaged, instead of a flat page.
    pub tree: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocationResponse {
    pub id: LocationId,
    pub parent_id: Option<LocationId>,
    pub kind: LocationKind,
    pub subtype: Option<String>,
    pub name: String,
    pub code: Option<String>,
    pub external_ref: Option<ExternalRefDto>,
    pub restock_from_location_id: Option<LocationId>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Location> for LocationResponse {
    fn from(location: Location) -> Self {
        Self {
            id: location.id,
            parent_id: location.parent_id,
            kind: location.kind,
            subtype: location.subtype,
            name: location.name,
            code: location.code,
            external_ref: location.external_ref.map(Into::into),
            restock_from_location_id: location.restock_from_location_id,
            is_active: location.is_active,
            created_at: location.created_at,
            updated_at: location.updated_at,
        }
    }
}

/// One node of `GET /v1/locations?tree=true`.
#[derive(Debug, Serialize)]
pub struct LocationTreeNode {
    #[serde(flatten)]
    pub location: LocationResponse,
    pub children: Vec<LocationTreeNode>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn external_ref_uses_type_in_json() {
        let body = json!({"kind": "SPACE", "name": "Hab 204",
                          "parentRef": {"source": "lyhost", "type": "hotel", "id": "7"}});
        let request: UpsertLocationByRefRequest = serde_json::from_value(body).unwrap();
        assert_eq!(request.parent_ref.unwrap().kind, "hotel");
    }

    #[test]
    fn tree_nodes_flatten_the_location() {
        let input = LocationInput {
            parent_id: None,
            kind: LocationKind::Site,
            subtype: Some("hotel".into()),
            name: "Hotel Sol".into(),
            code: None,
            restock_from_location_id: None,
        };
        let hotel = Location::create(crate::shared::ids::TenantId::new(), input, None).unwrap();
        let node = LocationTreeNode {
            location: hotel.into(),
            children: vec![],
        };
        let json = serde_json::to_value(node).unwrap();
        assert_eq!(
            (json["name"].as_str(), json["kind"].as_str()),
            (Some("Hotel Sol"), Some("SITE"))
        );
        assert!(json["children"].as_array().unwrap().is_empty());
    }
}
