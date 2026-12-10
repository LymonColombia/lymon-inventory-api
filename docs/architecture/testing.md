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
    mocks.rs         in-memory doubles for repo and service traits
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
| `services` | the real service over the doubles in `mocks.rs` | no       |
| `repos`    | Postgres, one fresh database per test via `#[sqlx::test]` | yes |
| `routes`   | the router via `tower::ServiceExt::oneshot`, services over doubles | no |

Repos are never mocked in their own tests: what they do is SQL, and only
Postgres can check it.

## Rules

- Tests go through the crate's public API (`lymon_inventory_api::...`). If a
  test needs something private, it is testing the wrong thing, or the item
  should be public.
- Start from a fixture and change only the fields the test is about:
  `ItemInput { kind: ItemKind::Asset, ..item_input() }`.
- A test name says the rule it checks: `an_asset_cannot_be_sellable`.
