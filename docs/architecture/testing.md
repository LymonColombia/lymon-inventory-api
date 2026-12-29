# Testing

All tests live under `tests/`, one folder per module of `src/`. Each folder is
its own test target, so a module's tests run on their own:

```bash
cargo test --test catalog
```

## Layout

```
tests/
  common/            shared by every target, never a target itself
    mod.rs
    fixtures.rs      valid inputs and entities to start a test from
    http.rs          build the app, sign LyHost tokens, send requests
    mocks.rs         doubles for services outside this API (the LyHost webhook)
  app/               config, router layers, health checks
  catalog/
    main.rs          target entry: pulls in common, declares the layers
    models/          one file per src/catalog/models/ file
    services/        added with the first service
    repos/           added with the first repo
    routes/          added with the first route
  counts/  locations/  outbox/  stock/   same shape
  shared/            one file per src/shared/ file, no layers
```

A test file has the name of the source file it covers:
`tests/catalog/models/item_dto.rs` tests `src/catalog/models/item_dto.rs`.

Each `main.rs` loads the helpers with
`#[path = "../common/mod.rs"] mod common;`. A target uses only some helpers,
so `common` allows dead code.

## What each layer tests and with what

| Layer      | Runs against                                    | Database |
| ---------- | ----------------------------------------------- | -------- |
| `models`   | the domain types and DTOs, no doubles           | no       |
| `repos`    | Postgres, one fresh database per test via `#[sqlx::test]` | yes |
| `services` | the real service and repos on that Postgres      | yes      |
| `routes`   | the whole router via `common::http::send` (`tower::ServiceExt::oneshot`) with signed test tokens | yes |

Repos are plain functions, not traits, so nothing in this API is mocked: what
services and routes do is mostly SQL in a transaction, and only Postgres can
check it. `#[sqlx::test]` gives each test its own database with the migrations
applied, so tests don't share rows and can run in parallel. Doubles in
`mocks.rs` are only for services outside this API, such as the LyHost webhook.

Tests that need no database use `common::http::offline_pool()`, which never
connects; it also shows how the API behaves when Postgres is down.

Route tests act as a caller from `common::http`: `owner()` (every permission),
`caller.colleague(&["INVENTORY_VIEW"])` (tenant-wide), or
`caller.scoped_colleague(&["INVENTORY_MANAGE"], &["h1"])` (one LyHost property),
and send `call(method, uri, &caller, body)`. Service-key calls use
`app_with_service_key(pool)` and `service_call(...)`.

Lower-level tests sign tokens with `common::http::sign(&claims)`. Start from
`staff_claims()` and add the role assignments the test needs with
`assignment(&["INVENTORY_MANAGE"], json!({"type": "TENANT"}))`.

## Rules

- Tests go through the crate's public API (`lymon_inventory_api::...`). If a
  test needs something private, it is testing the wrong thing, or the item
  should be public.
- Start from a fixture and change only the fields the test is about:
  `ItemInput { kind: ItemKind::Asset, ..item_input() }`.
- A test name says the rule it checks: `an_asset_cannot_be_sellable`.
