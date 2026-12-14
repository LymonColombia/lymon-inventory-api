use chrono::{DateTime, Utc};

use crate::shared::{
    error::DomainError,
    ids::{LocationId, TenantId},
    text_enum::text_enum,
    validate,
};

text_enum!(LocationKind {
    Site => "SITE",
    Space => "SPACE",
    Storage => "STORAGE",
    PointOfSale => "POINT_OF_SALE",
});

/// Link to an entity of another system, such as `lyhost / hotel_room / 204`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRef {
    pub source: String,
    pub kind: String,
    pub id: String,
}

impl ExternalRef {
    pub fn new(source: &str, kind: &str, id: &str) -> Result<Self, DomainError> {
        Ok(Self {
            source: validate::required(source, "External source", 50)?,
            kind: validate::required(kind, "External type", 50)?,
            id: validate::required(id, "External id", 100)?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct Location {
    pub id: LocationId,
    pub tenant_id: TenantId,
    pub parent_id: Option<LocationId>,
    pub kind: LocationKind,
    /// Free text such as HOTEL, ROOM or BAR. Stored uppercased.
    pub subtype: Option<String>,
    pub name: String,
    pub code: Option<String>,
    pub external_ref: Option<ExternalRef>,
    pub restock_from_location_id: Option<LocationId>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct LocationInput {
    pub parent_id: Option<LocationId>,
    pub kind: LocationKind,
    pub subtype: Option<String>,
    pub name: String,
    pub code: Option<String>,
    pub restock_from_location_id: Option<LocationId>,
}

impl LocationInput {
    fn normalized(self) -> Result<Self, DomainError> {
        Ok(Self {
            // Uppercase first: it can lengthen the text ("ß" → "SS").
            subtype: validate::optional(self.subtype.map(|s| s.to_uppercase()), "Subtype", 50)?,
            name: validate::required(&self.name, "Name", 120)?,
            code: validate::optional(self.code, "Code", 50)?,
            ..self
        })
    }
}

impl Location {
    pub fn create(
        tenant_id: TenantId,
        input: LocationInput,
        external_ref: Option<ExternalRef>,
    ) -> Result<Self, DomainError> {
        let input = input.normalized()?;
        let now = Utc::now();
        Ok(Self {
            id: LocationId::new(),
            tenant_id,
            parent_id: input.parent_id,
            kind: input.kind,
            subtype: input.subtype,
            name: input.name,
            code: input.code,
            external_ref,
            restock_from_location_id: input.restock_from_location_id,
            is_active: true,
            created_at: now,
            updated_at: now,
        })
    }

    /// `parent_ancestors` are all locations above the new parent, loaded by the service.
    pub fn update(
        &mut self,
        input: LocationInput,
        parent_ancestors: &[LocationId],
    ) -> Result<(), DomainError> {
        let input = input.normalized()?;
        if input.parent_id == Some(self.id) || parent_ancestors.contains(&self.id) {
            return Err(DomainError::rule("A location cannot be inside itself"));
        }
        if input.restock_from_location_id == Some(self.id) {
            return Err(DomainError::rule("A location cannot restock from itself"));
        }
        self.parent_id = input.parent_id;
        self.kind = input.kind;
        self.subtype = input.subtype;
        self.name = input.name;
        self.code = input.code;
        self.restock_from_location_id = input.restock_from_location_id;
        self.updated_at = Utc::now();
        Ok(())
    }
}
