use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::category::{Category, CategoryInput};
use crate::shared::{
    dto::{double_option, patched},
    ids::CategoryId,
};

/// `POST /v1/categories`
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCategoryRequest {
    pub name: String,
    pub description: Option<String>,
}

impl From<CreateCategoryRequest> for CategoryInput {
    fn from(request: CreateCategoryRequest) -> Self {
        Self {
            name: request.name,
            description: request.description,
        }
    }
}

/// `PATCH /v1/categories/{id}`. Missing fields keep their value.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCategoryRequest {
    pub name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    pub description: Option<Option<String>>,
}

impl UpdateCategoryRequest {
    pub fn merge(self, current: &Category) -> CategoryInput {
        CategoryInput {
            name: self.name.unwrap_or_else(|| current.name.clone()),
            description: patched(self.description, &current.description),
        }
    }
}

/// `GET /v1/categories`
/// Paged separately with [`PageParams`](crate::shared::pagination::PageParams).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListCategoriesQuery {
    /// Matches the name.
    pub q: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryResponse {
    pub id: CategoryId,
    pub name: String,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<Category> for CategoryResponse {
    fn from(category: Category) -> Self {
        Self {
            id: category.id,
            name: category.name,
            description: category.description,
            created_at: category.created_at,
            updated_at: category.updated_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::ids::TenantId;

    fn category() -> Category {
        let input = CategoryInput {
            name: "Minibar".into(),
            description: Some("Drinks".into()),
        };
        Category::create(TenantId::new(), input).unwrap()
    }

    #[test]
    fn patch_tells_missing_from_null() {
        let current = category();

        let missing: UpdateCategoryRequest = serde_json::from_str(r#"{"name": "Bar"}"#).unwrap();
        assert_eq!(
            missing.merge(&current).description.as_deref(),
            Some("Drinks")
        );

        let null: UpdateCategoryRequest = serde_json::from_str(r#"{"description": null}"#).unwrap();
        let input = null.merge(&current);
        assert_eq!((input.name.as_str(), input.description), ("Minibar", None));
    }
}
