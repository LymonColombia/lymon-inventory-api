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
    fn normalized(self) -> Result<Self, DomainError> {
        let contact_email =
            validate::required(&self.contact_email, "Contact email", 254)?.to_lowercase();
        let valid_email = contact_email.split_once('@').is_some_and(|(user, domain)| {
            !user.is_empty() && !domain.is_empty() && !domain.contains('@')
        });
        if !valid_email {
            return Err(DomainError::rule("Contact email is not valid"));
        }
        Ok(Self {
            name: validate::required(&self.name, "Name", 120)?,
            contact_email,
            contact_phone: validate::required(&self.contact_phone, "Contact phone", 30)?,
            country: validate::required(&self.country, "Country", 80)?,
            city: validate::required(&self.city, "City", 80)?,
            nit: validate::required(&self.nit, "NIT", 50)?.to_uppercase(),
        })
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> SupplierInput {
        SupplierInput {
            name: "Acme".into(),
            contact_email: " Sales@Acme.CO ".into(),
            contact_phone: "300".into(),
            country: "CO".into(),
            city: "Medellín".into(),
            nit: "900-a".into(),
        }
    }

    #[test]
    fn normalizes_email_and_nit() {
        let supplier = Supplier::create(TenantId::new(), input()).unwrap();
        assert_eq!(supplier.contact_email, "sales@acme.co");
        assert_eq!(supplier.nit, "900-A");
    }

    #[test]
    fn rejects_a_bad_email() {
        let bad = SupplierInput {
            contact_email: "acme.co".into(),
            ..input()
        };
        assert!(Supplier::create(TenantId::new(), bad).is_err());
    }
}
