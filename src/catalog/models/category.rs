use chrono::{DateTime, Utc};

use crate::shared::{
    error::DomainError,
    ids::{CategoryId, TenantId},
    validate,
};

#[derive(Debug, Clone)]
pub struct Category {
    pub id: CategoryId,
    pub tenant_id: TenantId,
    pub name: String,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The fields a user can set, on create and on update.
#[derive(Debug, Clone)]
pub struct CategoryInput {
    pub name: String,
    pub description: Option<String>,
}

impl CategoryInput {
    fn normalized(self) -> Result<Self, DomainError> {
        Ok(Self {
            name: validate::required(&self.name, "Name", 100)?,
            description: validate::optional(self.description, "Description", 500)?,
        })
    }
}

impl Category {
    pub fn create(tenant_id: TenantId, input: CategoryInput) -> Result<Self, DomainError> {
        let input = input.normalized()?;
        let now = Utc::now();
        Ok(Self {
            id: CategoryId::new(),
            tenant_id,
            name: input.name,
            description: input.description,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn update(&mut self, input: CategoryInput) -> Result<(), DomainError> {
        let input = input.normalized()?;
        self.name = input.name;
        self.description = input.description;
        self.updated_at = Utc::now();
        Ok(())
    }
}
