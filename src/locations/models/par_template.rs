use std::collections::HashSet;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use crate::shared::{
    error::DomainError,
    ids::{ItemId, ParTemplateId, TenantId},
    validate,
};

/// A reusable kit, such as "Standard double room".
#[derive(Debug, Clone)]
pub struct ParTemplate {
    pub id: ParTemplateId,
    pub tenant_id: TenantId,
    pub name: String,
    pub description: Option<String>,
    pub lines: Vec<ParLine>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParLine {
    pub item_id: ItemId,
    pub par_qty: Decimal,
}

impl ParTemplate {
    pub fn create(
        tenant_id: TenantId,
        name: &str,
        description: Option<String>,
        lines: Vec<ParLine>,
    ) -> Result<Self, DomainError> {
        let mut seen = HashSet::new();
        for (index, line) in lines.iter().enumerate() {
            validate::positive_quantity(line.par_qty, "Par quantity").map_err(|e| {
                DomainError::Line {
                    line: index,
                    message: e.to_string(),
                }
            })?;
            if !seen.insert(line.item_id) {
                return Err(DomainError::Line {
                    line: index,
                    message: "Item is repeated".into(),
                });
            }
        }
        let now = Utc::now();
        Ok(Self {
            id: ParTemplateId::new(),
            tenant_id,
            name: validate::required(name, "Name", 120)?,
            description: validate::optional(description, "Description", 500)?,
            lines,
            created_at: now,
            updated_at: now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_repeated_item() {
        let line = ParLine {
            item_id: ItemId::new(),
            par_qty: Decimal::ONE,
        };
        let result = ParTemplate::create(TenantId::new(), "Kit", None, vec![line.clone(), line]);
        assert!(matches!(result, Err(DomainError::Line { line: 1, .. })));
    }
}
