//! Test doubles for the repository and service boundaries.
//!
//! Each double implements the trait its real counterpart implements, keeps
//! its rows in memory, and is named after it: `InMemoryItemRepo` stands in for
//! the Postgres item repo. Service tests build the service on top of these, so
//! they run without a database. Repos themselves are tested against Postgres
//! with `#[sqlx::test]`, never with a double.
//!
//! Empty until the repo traits exist.
