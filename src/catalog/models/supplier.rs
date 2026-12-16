use chrono::{DateTime, Utc};

use crate::shared::{
    error::DomainError,
    ids::{SupplierId, TenantId},
    validate,
};

#[derive(Debug, Clone)]
pub struct Supplier {
    pub id: SupplierId,
    pub tenant_id: TenantId,
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub country: String,
    pub city: String,
    pub nit: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct SupplierInput {
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub country: String,
    pub city: String,
    pub nit: String,
}

impl SupplierInput {
    /// Email is stored lowercased and NIT uppercased, so uniqueness ignores case.
    /// The case changes before the length checks, because it can lengthen the
    /// text ("ß" → "SS").
    fn normalized(self) -> Result<Self, DomainError> {
        let contact_email =
            validate::required(&self.contact_email.to_lowercase(), "Contact email", 254)?;
        if !is_email(&contact_email) {
            return Err(DomainError::invalid("Contact email is not valid"));
        }
        Ok(Self {
            name: validate::required(&self.name, "Name", 120)?,
            contact_email,
            contact_phone: validate::required(&self.contact_phone, "Contact phone", 30)?,
            country: validate::required(&self.country, "Country", 80)?,
            city: validate::required(&self.city, "City", 80)?,
            nit: validate::required(&self.nit.to_uppercase(), "NIT", 50)?,
        })
    }
}

/// `local@domain` in the common form (RFC 5321 dot-atom, no quoted parts or IP
/// literals). Local part: up to 64 characters, letters, digits and
/// ``!#$%&'*+/=?^_`{|}~-``, with dots only between them. Domain: at least two
/// labels separated by dots, each 1-63 letters, digits or hyphens, not starting
/// or ending with a hyphen. No whitespace anywhere.
fn is_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    let atom_char = |c: char| c.is_alphanumeric() || "!#$%&'*+/=?^_`{|}~-".contains(c);
    let local_ok = local.chars().count() <= 64
        && local
            .split('.')
            .all(|atom| !atom.is_empty() && atom.chars().all(atom_char));
    let label_ok = |label: &str| {
        (1..=63).contains(&label.chars().count())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    let domain_ok = domain.contains('.') && domain.split('.').all(label_ok);
    local_ok && domain_ok
}

impl Supplier {
    pub fn create(tenant_id: TenantId, input: SupplierInput) -> Result<Self, DomainError> {
        let input = input.normalized()?;
        let now = Utc::now();
        Ok(Self {
            id: SupplierId::new(),
            tenant_id,
            name: input.name,
            contact_email: input.contact_email,
            contact_phone: input.contact_phone,
            country: input.country,
            city: input.city,
            nit: input.nit,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(&mut self, input: SupplierInput) -> Result<(), DomainError> {
        let input = input.normalized()?;
        self.name = input.name;
        self.contact_email = input.contact_email;
        self.contact_phone = input.contact_phone;
        self.country = input.country;
        self.city = input.city;
        self.nit = input.nit;
        self.updated_at = Utc::now();
        Ok(())
    }
}
