//! Which locations a caller may touch, as LyHost grants it.
//!
//! LyHost scopes a role to its own properties and units by id. Here those ids
//! are the `external_id` of locations, and a grant covers each such location
//! and everything below it. Turning a [`Scope`] into location ids needs the
//! location tree, so it comes with the locations module.

use std::collections::BTreeSet;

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
