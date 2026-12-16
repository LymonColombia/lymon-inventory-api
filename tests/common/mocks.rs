//! Doubles for services outside this API.
//!
//! Nothing inside the API is mocked: repos are plain functions over a
//! connection, and services and routes are tested on a throwaway Postgres
//! from `#[sqlx::test]` (see `docs/architecture/testing.md`). What goes here
//! are stand-ins for the systems this API calls, such as a fake LyHost webhook
//! receiver for the outbox dispatcher.
//!
//! Empty until the outbox dispatcher exists.
