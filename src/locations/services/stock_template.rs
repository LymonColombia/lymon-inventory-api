//! Stock template writes: create and apply.

use std::collections::HashMap;

use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    catalog::repos::item as item_repo,
    locations::{
        models::{
            location::Location,
            stock_template::{StockTemplate, StockTemplateItem},
            stock_template_dto::{
                ApplyStockTemplateRequest, CreateStockTemplateRequest, StockTemplateResponse,
            },
        },
        repos::{location as location_repo, stock_template as repo},
    },
    shared::{
        audit::{self, AuditEntity, AuditEntry},
        auth::{Permission, Principal},
        error::{AppError, DomainError},
        ids::{ItemId, LocationId, StockTemplateId},
        scope::location_not_found,
    },
    stock::{
        models::level::StockLevel,
        repos::level::{self as level_repo, LevelView, ThresholdPair},
        services::level as level_service,
    },
};

fn template_not_found() -> AppError {
    AppError::not_found("STOCK_TEMPLATE_NOT_FOUND", "Stock template not found")
}

pub async fn create(
    pool: &PgPool,
    principal: &Principal,
    request: CreateStockTemplateRequest,
) -> Result<StockTemplate, AppError> {
    principal.require(Permission::Manage)?;
    let tenant = principal.tenant_id;
    let items: Vec<StockTemplateItem> = request.items.into_iter().map(Into::into).collect();
    let template = StockTemplate::create(tenant, &request.name, request.description, items)?;
    let mut tx = pool.begin().await?;
    for (index, item) in template.items.iter().enumerate() {
        if item_repo::find(&mut *tx, tenant, item.item_id)
            .await?
            .is_none()
        {
            return Err(AppError::Domain(DomainError::Line {
                line: index,
                message: "Unknown item".into(),
            }));
        }
    }
    repo::insert(&mut tx, tenant, &template).await?;
    repo::insert_items(&mut tx, tenant, template.id, &template.items).await?;
    let after = audit::snapshot(&StockTemplateResponse::from(template.clone()));
    audit::record(
        &mut tx,
        principal,
        AuditEntry {
            action: "STOCK_TEMPLATE_CREATED",
            entity: AuditEntity::StockTemplate,
            entity_id: template.id.0,
            before: None,
            after: Some(after),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(template)
}

/// `POST /v1/stock-templates/{id}/apply`: copies each target quantity to
/// these locations, preserving each location's quantity and min_stock.
pub async fn apply(
    pool: &PgPool,
    principal: &Principal,
    template_id: StockTemplateId,
    request: ApplyStockTemplateRequest,
) -> Result<Vec<LevelView>, AppError> {
    let scope = principal.require(Permission::Manage)?;
    if request.location_ids.is_empty() {
        return Err(AppError::Domain(DomainError::rule(
            "At least one location is required",
        )));
    }
    let mut location_ids = request.location_ids;
    location_ids.sort_by_key(|id| id.0);
    location_ids.dedup();
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let template = repo::find(&mut tx, tenant, template_id)
        .await?
        .ok_or_else(template_not_found)?;

    let mut names: HashMap<ItemId, String> = HashMap::new();
    for (index, item) in template.items.iter().enumerate() {
        if let Some(item_model) = item_repo::find(&mut *tx, tenant, item.item_id).await? {
            names.insert(item.item_id, item_model.name);
        } else {
            return Err(AppError::Domain(DomainError::Line {
                line: index,
                message: "Unknown item".into(),
            }));
        }
    }

    let reach = location_repo::reach(&mut *tx, tenant, scope).await?;
    let mut locations: HashMap<LocationId, Location> = HashMap::new();
    for id in &location_ids {
        reach.check(*id)?;
        let location = location_repo::find_for_update(&mut *tx, tenant, *id)
            .await?
            .filter(|location| reach.contains(location.id))
            .ok_or_else(location_not_found)?;
        locations.insert(*id, location);
    }

    let item_ids: Vec<Uuid> = template.items.iter().map(|item| item.item_id.0).collect();
    let mut views: Vec<LevelView> = Vec::new();
    for id in &location_ids {
        let location = &locations[id];
        let current: HashMap<ItemId, StockLevel> =
            level_repo::lock_levels_at_location(&mut tx, tenant, *id, &item_ids)
                .await?
                .into_iter()
                .map(|level| (level.item_id, level))
                .collect();
        let pairs: Vec<ThresholdPair> = template
            .items
            .iter()
            .filter_map(|item| {
                let desired = Some(item.target_quantity);
                match current.get(&item.item_id) {
                    Some(level) if level.target_quantity == desired => None,
                    Some(level) => Some((item.item_id, level.min_stock, desired)),
                    None => Some((item.item_id, None, desired)),
                }
            })
            .collect();
        let updated: HashMap<ItemId, StockLevel> =
            level_repo::upsert_thresholds(&mut tx, tenant, *id, &pairs)
                .await?
                .into_iter()
                .map(|level| (level.item_id, level))
                .collect();

        for item in &template.items {
            let level = updated
                .get(&item.item_id)
                .or_else(|| current.get(&item.item_id))
                .cloned()
                .expect("a template item has a level after the upsert");
            views.push(LevelView {
                level,
                item_name: names[&item.item_id].clone(),
                location_name: location.name.clone(),
            });
        }

        for (item_id, _, _) in &pairs {
            level_service::record_target_audit(
                &mut tx,
                principal,
                location.id,
                &names[item_id],
                &location.name,
                current.get(item_id),
                &updated[item_id],
            )
            .await?;
        }
    }
    tx.commit().await?;
    views.sort_by(|a, b| {
        (
            a.location_name.to_lowercase(),
            a.level.location_id,
            a.item_name.to_lowercase(),
            a.level.item_id,
        )
            .cmp(&(
                b.location_name.to_lowercase(),
                b.level.location_id,
                b.item_name.to_lowercase(),
                b.level.item_id,
            ))
    });
    Ok(views)
}
