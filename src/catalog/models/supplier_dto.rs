use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::supplier::{Supplier, SupplierInput};
use crate::shared::ids::SupplierId;

/// `POST /v1/suppliers`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSupplierRequest {
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub country: String,
    pub city: String,
    pub nit: String,
}

impl From<CreateSupplierRequest> for SupplierInput {
    fn from(request: CreateSupplierRequest) -> Self {
        Self {
            name: request.name,
            contact_email: request.contact_email,
            contact_phone: request.contact_phone,
            country: request.country,
            city: request.city,
            nit: request.nit,
        }
    }
}

/// `PATCH /v1/suppliers/{id}`. Missing fields keep their value.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSupplierRequest {
    pub name: Option<String>,
    pub contact_email: Option<String>,
    pub contact_phone: Option<String>,
    pub country: Option<String>,
    pub city: Option<String>,
    pub nit: Option<String>,
}

impl UpdateSupplierRequest {
    pub fn merge(self, current: &Supplier) -> SupplierInput {
        SupplierInput {
            name: self.name.unwrap_or_else(|| current.name.clone()),
            contact_email: self
                .contact_email
                .unwrap_or_else(|| current.contact_email.clone()),
            contact_phone: self
                .contact_phone
                .unwrap_or_else(|| current.contact_phone.clone()),
            country: self.country.unwrap_or_else(|| current.country.clone()),
            city: self.city.unwrap_or_else(|| current.city.clone()),
            nit: self.nit.unwrap_or_else(|| current.nit.clone()),
        }
    }
}

/// `GET /v1/suppliers`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSuppliersQuery {
    /// Matches name or NIT.
    pub q: Option<String>,
}

/// `DELETE /v1/suppliers/{id}?unassignItems=true`
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSupplierQuery {
    /// Remove the supplier from its items instead of failing with `SUPPLIER_HAS_ITEMS`.
    #[serde(default)]
    pub unassign_items: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SupplierResponse {
    pub id: SupplierId,
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub country: String,
    pub city: String,
    pub nit: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Supplier> for SupplierResponse {
    fn from(supplier: Supplier) -> Self {
        Self {
            id: supplier.id,
            name: supplier.name,
            contact_email: supplier.contact_email,
            contact_phone: supplier.contact_phone,
            country: supplier.country,
            city: supplier.city,
            nit: supplier.nit,
            created_at: supplier.created_at,
            updated_at: supplier.updated_at,
        }
    }
}
