//! Which locations a caller may touch, as LyHost grants it.
//!
//! LyHost scopes a role to its own properties and units by id. Here those ids
//! are the `external_id` of locations, and a grant covers each such location
//! and everything below it. Turning a [`Scope`] into location ids needs the
//! location tree, so it comes with the locations module.

use std::collections::{BTreeSet, HashSet};

use uuid::Uuid;

use super::{error::AppError, ids::LocationId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// Every location of the tenant: owners and `TENANT` role assignments.
    Tenant,
    /// Locations whose `external_id` is one of these LyHost property or unit
    /// ids, and their subtrees.
    Resources(BTreeSet<String>),
}

impl Scope {
    /// Both scopes together: a caller with two role assignments reaches what
    /// either of them reaches.
    pub fn union(self, other: Scope) -> Scope {
        match (self, other) {
            (Scope::Tenant, _) | (_, Scope::Tenant) => Scope::Tenant,
            (Scope::Resources(mut mine), Scope::Resources(theirs)) => {
                mine.extend(theirs);
                Scope::Resources(mine)
            }
        }
    }

    pub fn is_tenant_wide(&self) -> bool {
        matches!(self, Scope::Tenant)
    }
}

/// The locations a [`Scope`] reaches in one tenant, resolved against its
/// location tree by `locations::repos::location::reach`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// Every location of the tenant.
    All,
    /// Only these: the granted locations and everything below them.
    Only(HashSet<LocationId>),
}

impl Reach {
    pub fn contains(&self, id: LocationId) -> bool {
        match self {
            Reach::All => true,
            Reach::Only(ids) => ids.contains(&id),
        }
    }

    /// 404 for a location outside the reach: the same answer as a location
    /// that doesn't exist, so the caller can't tell them apart.
    pub fn check(&self, id: LocationId) -> Result<(), AppError> {
        if self.contains(id) {
            Ok(())
        } else {
            Err(location_not_found())
        }
    }

    /// For SQL filters: `None` means no filter, otherwise `id = ANY($n)`.
    pub fn ids(&self) -> Option<Vec<Uuid>> {
        match self {
            Reach::All => None,
            Reach::Only(ids) => Some(ids.iter().map(|id| id.0).collect()),
        }
    }
}

pub fn location_not_found() -> AppError {
    AppError::not_found("LOCATION_NOT_FOUND", "Location not found")
}
