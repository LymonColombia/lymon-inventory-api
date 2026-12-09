use uuid::Uuid;

/// The LyHost user (or the user the backend acts for) behind a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Actor {
    pub id: Uuid,
    pub email: String,
}
