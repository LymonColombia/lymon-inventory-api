use std::collections::HashSet;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;

use crate::shared::{
    error::DomainError,
    ids::{ItemId, StockTemplateId, TenantId},
    validate,
};

/// A reusable list of items and how many of each a location should hold,
/// such as "Standard double room": 4 towels, 2 waters.
#[derive(Debug, Clone)]
pub struct StockTemplate {
    pub id: StockTemplateId,
    pub tenant_id: TenantId,
    pub name: String,
    pub description: Option<String>,
    pub items: Vec<StockTemplateItem>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockTemplateItem {
    pub item_id: ItemId,
    pub target_quantity: Decimal,
}

impl StockTemplate {
    pub fn create(
        tenant_id: TenantId,
        name: &str,
        description: Option<String>,
        items: Vec<StockTemplateItem>,
    ) -> Result<Self, DomainError> {
        let mut seen = HashSet::new();
        for (index, item) in items.iter().enumerate() {
            validate::positive_quantity(item.target_quantity, "Target quantity").map_err(|e| {
                DomainError::Line {
                    line: index,
                    message: e.to_string(),
                }
            })?;
            if !seen.insert(item.item_id) {
                return Err(DomainError::Line {
                    line: index,
                    message: "Item is repeated".into(),
                });
            }
        }
        let now = Utc::now();
        Ok(Self {
            id: StockTemplateId::new(),
            tenant_id,
            name: validate::required(name, "Name", 120)?,
            description: validate::optional(description, "Description", 500)?,
            items,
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
        let towel = StockTemplateItem {
            item_id: ItemId::new(),
            target_quantity: Decimal::ONE,
        };
        let result =
            StockTemplate::create(TenantId::new(), "Kit", None, vec![towel.clone(), towel]);
        assert!(matches!(result, Err(DomainError::Line { line: 1, .. })));
    }
}
