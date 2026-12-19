//! SQL for `locations`. Deleted rows (`deleted_at` set) are invisible here.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sqlx::PgExecutor;
use uuid::Uuid;

use crate::{
    locations::models::location::{ExternalRef, Location, LocationKind},
    shared::{
        ids::{LocationId, TenantId},
        pagination::PageRequest,
        scope::{Reach, Scope},
    },
};

/// LyHost's role scopes name its properties and units by these refs.
const LYHOST: &str = "lyhost";

struct Row {
    id: Uuid,
    tenant_id: Uuid,
    parent_id: Option<Uuid>,
    kind: String,
    subtype: Option<String>,
    name: String,
    code: Option<String>,
    external_source: Option<String>,
    external_type: Option<String>,
    external_id: Option<String>,
    restock_from_location_id: Option<Uuid>,
    is_active: bool,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl Row {
    fn into_location(self) -> Result<Location, sqlx::Error> {
        let external_ref = match (self.external_source, self.external_type, self.external_id) {
            (Some(source), Some(kind), Some(id)) => Some(ExternalRef { source, kind, id }),
            _ => None,
        };
        Ok(Location {
            id: LocationId(self.id),
            tenant_id: TenantId(self.tenant_id),
            parent_id: self.parent_id.map(LocationId),
            kind: LocationKind::parse(&self.kind).map_err(|e| sqlx::Error::Decode(Box::new(e)))?,
            subtype: self.subtype,
            name: self.name,
            code: self.code,
            external_ref,
            restock_from_location_id: self.restock_from_location_id.map(LocationId),
            is_active: self.is_active,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

fn locations(rows: Vec<Row>) -> Result<Vec<Location>, sqlx::Error> {
    rows.into_iter().map(Row::into_location).collect()
}

/// The locations a scope reaches: for LyHost property and unit ids, the
/// locations with those refs and everything below them.
pub async fn reach(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    scope: &Scope,
) -> Result<Reach, sqlx::Error> {
    let Scope::Resources(resources) = scope else {
        return Ok(Reach::All);
    };
    let resources: Vec<String> = resources.iter().cloned().collect();
    let ids = sqlx::query_scalar!(
        r#"WITH RECURSIVE reached AS (
               SELECT id FROM locations
               WHERE tenant_id = $1 AND deleted_at IS NULL
                 AND external_source = $2 AND external_id = ANY($3)
               UNION
               SELECT l.id FROM locations l
               JOIN reached r ON l.parent_id = r.id
               WHERE l.tenant_id = $1 AND l.deleted_at IS NULL
           )
           SELECT id AS "id!" FROM reached"#,
        tenant.0,
        LYHOST,
        &resources,
    )
    .fetch_all(db)
    .await?;
    Ok(Reach::Only(
        ids.into_iter().map(LocationId).collect::<HashSet<_>>(),
    ))
}

pub async fn insert(db: impl PgExecutor<'_>, location: &Location) -> Result<(), sqlx::Error> {
    let external = location.external_ref.as_ref();
    sqlx::query!(
        "INSERT INTO locations (id, tenant_id, parent_id, kind, subtype, name, code,
                                external_source, external_type, external_id,
                                restock_from_location_id, is_active, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
        location.id.0,
        location.tenant_id.0,
        location.parent_id.map(|id| id.0),
        location.kind.as_str(),
        location.subtype,
        location.name,
        location.code,
        external.map(|r| r.source.as_str()),
        external.map(|r| r.kind.as_str()),
        external.map(|r| r.id.as_str()),
        location.restock_from_location_id.map(|id| id.0),
        location.is_active,
        location.created_at,
        location.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn update(db: impl PgExecutor<'_>, location: &Location) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE locations
         SET parent_id = $3, kind = $4, subtype = $5, name = $6, code = $7,
             restock_from_location_id = $8, is_active = $9, updated_at = $10
         WHERE tenant_id = $1 AND id = $2",
        location.tenant_id.0,
        location.id.0,
        location.parent_id.map(|id| id.0),
        location.kind.as_str(),
        location.subtype,
        location.name,
        location.code,
        location.restock_from_location_id.map(|id| id.0),
        location.is_active,
        location.updated_at,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn soft_delete(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<(), sqlx::Error> {
    sqlx::query!(
        "UPDATE locations SET deleted_at = now() WHERE tenant_id = $1 AND id = $2",
        tenant.0,
        id.0,
    )
    .execute(db)
    .await?;
    Ok(())
}

pub async fn find(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<Option<Location>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, parent_id, kind, subtype, name, code, external_source,
                external_type, external_id, restock_from_location_id, is_active, created_at,
                updated_at
         FROM locations WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?
    .map(Row::into_location)
    .transpose()
}

/// Whether the location exists, share-locking it until the transaction ends
/// so it cannot be deleted while a new reference to it is saved.
pub async fn lock_active(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<bool, sqlx::Error> {
    let row = sqlx::query_scalar!(
        "SELECT id FROM locations WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL FOR SHARE",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?;
    Ok(row.is_some())
}

/// The ids that exist among `ids`, share-locking each until the transaction
/// ends. The caller checks the reach separately.
pub async fn lock_active_many(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    ids: &[LocationId],
) -> Result<Vec<LocationId>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let location_ids: Vec<Uuid> = ids.iter().map(|id| id.0).collect();
    let found = sqlx::query_scalar!(
        "SELECT id FROM locations WHERE tenant_id = $1 AND id = ANY($2) AND deleted_at IS NULL FOR SHARE",
        tenant.0,
        &location_ids,
    )
    .fetch_all(db)
    .await?;
    Ok(found.into_iter().map(LocationId).collect())
}

/// The location, locked until the transaction ends.
pub async fn find_for_update(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<Option<Location>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, parent_id, kind, subtype, name, code, external_source,
                external_type, external_id, restock_from_location_id, is_active, created_at,
                updated_at
         FROM locations WHERE tenant_id = $1 AND id = $2 AND deleted_at IS NULL
         FOR UPDATE",
        tenant.0,
        id.0,
    )
    .fetch_optional(db)
    .await?
    .map(Row::into_location)
    .transpose()
}

/// The location with this external ref, locked until the transaction ends.
pub async fn find_by_ref_for_update(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    external: &ExternalRef,
) -> Result<Option<Location>, sqlx::Error> {
    sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, parent_id, kind, subtype, name, code, external_source,
                external_type, external_id, restock_from_location_id, is_active, created_at,
                updated_at
         FROM locations
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND external_source = $2 AND external_type = $3 AND external_id = $4
         FOR UPDATE",
        tenant.0,
        external.source,
        external.kind,
        external.id,
    )
    .fetch_optional(db)
    .await?
    .map(Row::into_location)
    .transpose()
}

/// Every location above `id`, nearest first. Empty for a top-level location.
pub async fn ancestors(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<Vec<LocationId>, sqlx::Error> {
    let ids = sqlx::query_scalar!(
        r#"WITH RECURSIVE up AS (
               SELECT parent_id, 1 AS depth FROM locations WHERE tenant_id = $1 AND id = $2
               UNION ALL
               SELECT l.parent_id, up.depth + 1 FROM locations l
               JOIN up ON l.id = up.parent_id
               WHERE l.tenant_id = $1 AND up.depth < 100
           )
           SELECT parent_id AS "id!" FROM up WHERE parent_id IS NOT NULL ORDER BY depth"#,
        tenant.0,
        id.0,
    )
    .fetch_all(db)
    .await?;
    Ok(ids.into_iter().map(LocationId).collect())
}

pub async fn has_children(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
             SELECT 1 FROM locations
             WHERE tenant_id = $1 AND parent_id = $2 AND deleted_at IS NULL
         ) AS "exists!""#,
        tenant.0,
        id.0,
    )
    .fetch_one(db)
    .await
}

/// Whether another location restocks from this one.
pub async fn is_restock_source(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
             SELECT 1 FROM locations
             WHERE tenant_id = $1 AND restock_from_location_id = $2 AND deleted_at IS NULL
         ) AS "exists!""#,
        tenant.0,
        id.0,
    )
    .fetch_one(db)
    .await
}

/// Whether any item has stock in the location.
pub async fn has_stock(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    id: LocationId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar!(
        r#"SELECT EXISTS (
             SELECT 1 FROM stock_levels
             WHERE tenant_id = $1 AND location_id = $2 AND quantity > 0
         ) AS "exists!""#,
        tenant.0,
        id.0,
    )
    .fetch_one(db)
    .await
}

/// Filters for [`list`]; `None` means "any".
#[derive(Debug, Default, Clone)]
pub struct LocationFilter<'a> {
    pub parent_id: Option<LocationId>,
    pub kind: Option<LocationKind>,
    /// Matches anywhere in the name or code, ignoring case.
    pub q: Option<&'a str>,
}

/// One page of the locations the caller reaches, by name.
pub async fn list(
    db: impl PgExecutor<'_> + Copy,
    tenant: TenantId,
    reach: &Reach,
    filter: &LocationFilter<'_>,
    page: PageRequest,
) -> Result<(Vec<Location>, u64), sqlx::Error> {
    let reached = reach.ids();
    let parent = filter.parent_id.map(|id| id.0);
    let kind = filter.kind.map(LocationKind::as_str);
    let rows = sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, parent_id, kind, subtype, name, code, external_source,
                external_type, external_id, restock_from_location_id, is_active, created_at,
                updated_at
         FROM locations
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND ($2::uuid[] IS NULL OR id = ANY($2))
           AND ($3::uuid IS NULL OR parent_id = $3)
           AND ($4::text IS NULL OR kind = $4)
           AND ($5::text IS NULL
                OR strpos(lower(name), lower($5)) > 0
                OR strpos(lower(coalesce(code, '')), lower($5)) > 0)
         ORDER BY lower(name), id
         LIMIT $6 OFFSET $7",
        tenant.0,
        reached.as_deref(),
        parent,
        kind,
        filter.q,
        page.limit(),
        page.offset(),
    )
    .fetch_all(db)
    .await?;
    let total = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM locations
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND ($2::uuid[] IS NULL OR id = ANY($2))
           AND ($3::uuid IS NULL OR parent_id = $3)
           AND ($4::text IS NULL OR kind = $4)
           AND ($5::text IS NULL
                OR strpos(lower(name), lower($5)) > 0
                OR strpos(lower(coalesce(code, '')), lower($5)) > 0)"#,
        tenant.0,
        reached.as_deref(),
        parent,
        kind,
        filter.q,
    )
    .fetch_one(db)
    .await?;
    Ok((locations(rows)?, total.try_into().unwrap_or(0)))
}

/// Every location the caller reaches, unpaged, for the tree view.
pub async fn all(
    db: impl PgExecutor<'_>,
    tenant: TenantId,
    reach: &Reach,
) -> Result<Vec<Location>, sqlx::Error> {
    let reached = reach.ids();
    let rows = sqlx::query_as!(
        Row,
        "SELECT id, tenant_id, parent_id, kind, subtype, name, code, external_source,
                external_type, external_id, restock_from_location_id, is_active, created_at,
                updated_at
         FROM locations
         WHERE tenant_id = $1 AND deleted_at IS NULL
           AND ($2::uuid[] IS NULL OR id = ANY($2))
         ORDER BY lower(name), id",
        tenant.0,
        reached.as_deref(),
    )
    .fetch_all(db)
    .await?;
    locations(rows)
}
