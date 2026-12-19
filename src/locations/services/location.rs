//! Location writes: one transaction each, with its audit row.
//!
//! Every write is checked against the caller's reach: the location, and any
//! new parent or restock source it is given, must be locations the caller
//! manages. Moving a location to the top of the tree needs tenant-wide access.

use sqlx::{PgConnection, PgPool};

use crate::{
    locations::{
        models::{
            location::{ExternalRef, Location, LocationInput},
            location_dto::{LocationResponse, UpdateLocationRequest, UpsertLocationByRefRequest},
        },
        repos::location as repo,
    },
    shared::{
        audit::{self, AuditEntity, AuditEntry},
        auth::{Permission, Principal},
        error::AppError,
        ids::{LocationId, TenantId},
        scope::{Reach, Scope, location_not_found},
    },
};

fn snapshot(location: &Location) -> serde_json::Value {
    audit::snapshot(&LocationResponse::from(location.clone()))
}

/// The locations the caller holds `permission` in.
pub async fn reach(
    pool: &PgPool,
    principal: &Principal,
    permission: Permission,
) -> Result<Reach, AppError> {
    let scope = principal.require(permission)?;
    Ok(repo::reach(pool, principal.tenant_id, scope).await?)
}

/// A location the caller may point at (as a parent or a restock source): it
/// exists, in the tenant, within reach. 404 otherwise. It stays share-locked
/// until the transaction ends, so it cannot be deleted meanwhile.
async fn check_target(
    conn: &mut PgConnection,
    tenant: TenantId,
    reach: &Reach,
    id: LocationId,
) -> Result<(), AppError> {
    if reach.contains(id) && repo::lock_active(&mut *conn, tenant, id).await? {
        Ok(())
    } else {
        Err(location_not_found())
    }
}

fn require_tenant_wide(scope: &Scope) -> Result<(), AppError> {
    if scope.is_tenant_wide() {
        Ok(())
    } else {
        Err(AppError::Forbidden(
            "Only tenant-wide access can place a location at the top level".into(),
        ))
    }
}

/// Checks the parent and restock source `input` gives `current` (`None` for
/// a new location), and returns the new parent's ancestors for the model's
/// cycle check. A parent or source the location already had is not checked
/// again: a scoped manager can still edit a location whose parent is outside
/// their reach, or that sits at the top level.
async fn check_placement(
    conn: &mut PgConnection,
    tenant: TenantId,
    scope: &Scope,
    reach: &Reach,
    input: &LocationInput,
    current: Option<&Location>,
) -> Result<Vec<LocationId>, AppError> {
    let mut ancestors = Vec::new();
    if current.is_none_or(|current| current.parent_id != input.parent_id) {
        match input.parent_id {
            Some(parent) => {
                check_target(conn, tenant, reach, parent).await?;
                ancestors = repo::ancestors(&mut *conn, tenant, parent).await?;
            }
            None => require_tenant_wide(scope)?,
        }
    }
    if let Some(source) = input.restock_from_location_id
        && current.is_none_or(|current| current.restock_from_location_id != Some(source))
    {
        check_target(conn, tenant, reach, source).await?;
    }
    Ok(ancestors)
}

async fn record(
    conn: &mut PgConnection,
    principal: &Principal,
    action: &'static str,
    id: LocationId,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
) -> Result<(), AppError> {
    audit::record(
        conn,
        principal,
        AuditEntry {
            action,
            entity: AuditEntity::Location,
            entity_id: id.0,
            before,
            after,
        },
    )
    .await?;
    Ok(())
}

pub async fn create(
    pool: &PgPool,
    principal: &Principal,
    input: LocationInput,
) -> Result<Location, AppError> {
    let scope = principal.require(Permission::Manage)?;
    let mut tx = pool.begin().await?;
    let reach = repo::reach(&mut *tx, principal.tenant_id, scope).await?;
    check_placement(&mut tx, principal.tenant_id, scope, &reach, &input, None).await?;
    let location = Location::create(principal.tenant_id, input, None)?;
    repo::insert(&mut *tx, &location).await?;
    record(
        &mut tx,
        principal,
        "LOCATION_CREATED",
        location.id,
        None,
        Some(snapshot(&location)),
    )
    .await?;
    tx.commit().await?;
    Ok(location)
}

pub async fn update(
    pool: &PgPool,
    principal: &Principal,
    id: LocationId,
    request: UpdateLocationRequest,
) -> Result<Location, AppError> {
    let scope = principal.require(Permission::Manage)?;
    let mut tx = pool.begin().await?;
    let reach = repo::reach(&mut *tx, principal.tenant_id, scope).await?;
    let mut location = repo::find_for_update(&mut *tx, principal.tenant_id, id)
        .await?
        .filter(|location| reach.contains(location.id))
        .ok_or_else(location_not_found)?;
    let before = snapshot(&location);
    let is_active = request.is_active;
    let input = request.merge(&location);
    let ancestors = check_placement(
        &mut tx,
        principal.tenant_id,
        scope,
        &reach,
        &input,
        Some(&location),
    )
    .await?;
    location.update(input, &ancestors)?;
    if let Some(is_active) = is_active {
        location.is_active = is_active;
    }
    repo::update(&mut *tx, &location).await?;
    if let Some((before, after)) = audit::changes(&before, &snapshot(&location)) {
        record(
            &mut tx,
            principal,
            "LOCATION_UPDATED",
            id,
            Some(before),
            Some(after),
        )
        .await?;
    }
    tx.commit().await?;
    Ok(location)
}

/// Soft delete, once nothing depends on the location: no children, no
/// stock, and no location restocking from it.
pub async fn delete(pool: &PgPool, principal: &Principal, id: LocationId) -> Result<(), AppError> {
    let scope = principal.require(Permission::Manage)?;
    let mut tx = pool.begin().await?;
    let tenant = principal.tenant_id;
    let reach = repo::reach(&mut *tx, tenant, scope).await?;
    let location = repo::find_for_update(&mut *tx, tenant, id)
        .await?
        .filter(|location| reach.contains(location.id))
        .ok_or_else(location_not_found)?;
    if repo::has_children(&mut *tx, tenant, id).await? {
        return Err(AppError::conflict(
            "LOCATION_HAS_CHILDREN",
            "The location has locations inside it; delete or move them first",
        ));
    }
    if repo::has_stock(&mut *tx, tenant, id).await? {
        return Err(AppError::conflict(
            "LOCATION_HAS_STOCK",
            "The location still holds stock; move it out first",
        ));
    }
    if repo::is_restock_source(&mut *tx, tenant, id).await? {
        return Err(AppError::conflict(
            "LOCATION_IS_RESTOCK_SOURCE",
            "Other locations restock from this one; change their source first",
        ));
    }
    repo::soft_delete(&mut *tx, tenant, id).await?;
    record(
        &mut tx,
        principal,
        "LOCATION_DELETED",
        id,
        Some(snapshot(&location)),
        None,
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// `PUT /v1/locations/by-ref/...`: the location with this ref is created, or
/// updated if it exists. Returns it and whether it was created.
pub async fn upsert_by_ref(
    pool: &PgPool,
    principal: &Principal,
    external: ExternalRef,
    request: UpsertLocationByRefRequest,
) -> Result<(Location, bool), AppError> {
    let scope = principal.require(Permission::Manage)?;
    let tenant = principal.tenant_id;
    let mut tx = pool.begin().await?;
    let reach = repo::reach(&mut *tx, tenant, scope).await?;

    let parent_id = match (request.parent_id, request.parent_ref.clone()) {
        (Some(_), Some(_)) => {
            return Err(AppError::validation("Send parentId or parentRef, not both"));
        }
        (Some(id), None) => Some(id),
        (None, Some(parent_ref)) => {
            let parent_ref = ExternalRef::try_from(parent_ref)?;
            let parent = repo::find_by_ref_for_update(&mut *tx, tenant, &parent_ref)
                .await?
                .ok_or_else(location_not_found)?;
            Some(parent.id)
        }
        (None, None) => None,
    };
    let input = request.into_input(parent_id);
    let existing = repo::find_by_ref_for_update(&mut *tx, tenant, &external).await?;
    if let Some(location) = &existing {
        reach.check(location.id)?;
    }
    let ancestors =
        check_placement(&mut tx, tenant, scope, &reach, &input, existing.as_ref()).await?;

    let (location, created) = match existing {
        Some(mut location) => {
            let before = snapshot(&location);
            location.update(input, &ancestors)?;
            repo::update(&mut *tx, &location).await?;
            if let Some((before, after)) = audit::changes(&before, &snapshot(&location)) {
                record(
                    &mut tx,
                    principal,
                    "LOCATION_UPDATED",
                    location.id,
                    Some(before),
                    Some(after),
                )
                .await?;
            }
            (location, false)
        }
        None => {
            let location = Location::create(tenant, input, Some(external))?;
            repo::insert(&mut *tx, &location).await?;
            record(
                &mut tx,
                principal,
                "LOCATION_CREATED",
                location.id,
                None,
                Some(snapshot(&location)),
            )
            .await?;
            (location, true)
        }
    };
    tx.commit().await?;
    Ok((location, created))
}
