//! Pieces shared by the request and response DTOs of every module.

use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use super::actor::Actor;

/// A related row embedded in a response, such as `category: {id, name}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NamedRef<Id> {
    pub id: Id,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActorResponse {
    pub id: Uuid,
    pub email: String,
}

impl From<Actor> for ActorResponse {
    fn from(actor: Actor) -> Self {
        Self {
            id: actor.id,
            email: actor.email,
        }
    }
}

/// For PATCH fields that can be cleared. Use with `#[serde(default, deserialize_with = ...)]`:
/// - field missing → `None` (keep the current value)
/// - `null` → `Some(None)` (clear it)
/// - a value → `Some(Some(value))`
pub fn double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// The new value of a clearable PATCH field: the change if sent, else the current value.
pub fn patched<T: Clone>(change: Option<Option<T>>, current: &Option<T>) -> Option<T> {
    change.unwrap_or_else(|| current.clone())
}
