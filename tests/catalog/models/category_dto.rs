use lymon_inventory_api::{
    catalog::models::{
        category::{Category, CategoryInput},
        category_dto::UpdateCategoryRequest,
    },
    shared::ids::TenantId,
};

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
