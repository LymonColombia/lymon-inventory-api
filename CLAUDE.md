# lymon-inventory-api

General-purpose inventory API in Rust (Axum 0.8, SQLx 0.9, Postgres). LyHost is
the first consumer. Design and data flows: `docs/architecture/data-model-and-flows.md`.
Testing layout: `docs/architecture/testing.md`.

## Commands

```bash
docker compose up -d                          # Postgres on 127.0.0.1:5434
cargo run                                     # needs DATABASE_URL and LYHOST_JWT_SECRET (.env.example)
cargo test                                    # every test target; needs Postgres running
cargo test --test catalog                     # one module's tests
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo sqlx prepare                            # after adding or changing a sqlx::query! macro
SQLX_OFFLINE=true cargo build                 # build without a database, from .sqlx/
```

`sqlx::query!` checks SQL against the live schema at build time whenever
`DATABASE_URL` is set, even if `.sqlx/` exists. So on a fresh database, apply the
migrations before the first `cargo build`, `cargo run` or `cargo test`:

```bash
docker compose up -d
cargo sqlx migrate run                        # creates the tables the queries are checked against
```

or build without the database: `SQLX_OFFLINE=true cargo run` (the server then
applies the migrations itself at startup). `#[sqlx::test]` tests create their own
throwaway databases, but the build that compiles them still needs the migrated
one. Commit the `.sqlx/` folder that `cargo sqlx prepare` writes, so builds
without a database keep working.

## Layout

One crate, organized by feature: `catalog`, `locations`, `stock`, `counts`,
`outbox`, plus `shared` for what every module uses (ids, errors, pagination,
DTO helpers, validation). Each feature has the same layer folders, one file
per entity:

| Folder      | Holds                                            | May import            |
| ----------- | ------------------------------------------------ | --------------------- |
| `models/`   | domain types, their rules, enums; `<entity>_dto.rs` for request/response shapes and `From` conversions | std, serde, chrono, rust_decimal, uuid, `shared` — never sqlx or axum |
| `repos/`    | SQL                                              | models, sqlx          |
| `services/` | use cases: load, apply rules, save; return domain types, never DTOs | models, repos |
| `routes/`   | HTTP: extract, call the service, convert to the response DTO | DTOs, services, axum |

## Conventions

- **Naming.** Files are `snake_case`. Types carry no suffix naming their kind:
  `ItemKind`, never `ItemKindEnum` or `ItemKindStruct`.
- **Enums.** An enum lives in the file of the entity that uses it
  (`ItemKind` in `catalog/models/item.rs`). Give it its own file, named after
  the type (`item_kind.rs`, in the same `models/` folder), when either holds:
  - more than one entity uses it. If those entities are in different modules,
    the file goes in `src/shared/` instead;
  - it grows big: many variants, several methods, or conversion logic of its own.
  Before writing a new enum, check both conditions and place it accordingly.
  When an existing enum starts to meet one, move it out in the same change.
  Enums stored as text use the `text_enum!` macro from `shared/text_enum.rs`.
- **Ids.** One newtype per table via `id_type!` in `shared/ids.rs`.
- **Errors.** Model rules return `Result<_, DomainError>` (`shared/error.rs`).
  Use `DomainError::invalid("...")` for a bad field (missing, too long, malformed:
  answers 400 `VALIDATION_ERROR`) and `DomainError::rule("...")` for a broken
  business rule (400 `DOMAIN_RULE_VIOLATION`). Not-found codes are per entity,
  e.g. `CATEGORY_NOT_FOUND`.
- **Audit.** Every write records one row with `shared::audit::record` in its
  transaction. Updates store only what changed: `audit::changes(&snapshot(&before),
  &snapshot(&after))`, and nothing when nothing changed. Deletes are soft
  (`deleted_at`), and repos never return deleted rows.
- **DTOs.** JSON is camelCase. PATCH bodies use `double_option` / `patched`
  from `shared/dto.rs` to tell a missing field from `null`.
- **Handlers** (`routes/`). Take `Principal` and check
  `principal.require(Permission::…)?` first. Use `shared::extract::{Json, Query, Path}`,
  never Axum's, so bad input answers 400 in the API's error shape. Return
  `Result<ApiResponse<T>, AppError>` (`NoContent` for deletes). Keep them thin: writes
  go through a service.
- **Scope.** Location-bound handlers and services resolve the caller's reach with
  `locations::services::location::reach(pool, &principal, Permission::…)` (or
  `repos::location::reach` inside a transaction) and check every location with
  `reach.check(id)?`, which answers 404 `LOCATION_NOT_FOUND`, the same as a
  missing row. List queries filter with `reach.ids()` (`$n::uuid[] IS NULL OR id = ANY($n)`).
  The catalog (items, categories, suppliers) is tenant-wide and skips this.
- **Services** open the transaction, apply the model rule, call repo functions on the
  same `&mut PgConnection`, write `shared::audit::record` in that transaction, and
  return domain types. Repos are plain functions over `&mut PgConnection`, not traits.
- **HTTP errors.** `AppError` in `shared/error.rs`. Database errors convert with `?`:
  unique violations become 409 with a code per constraint (`unique_conflict`; add one
  when a migration adds a unique index), foreign key violations 409, check violations
  400, no row 404.
- **Lists.** Pagination is shared: handlers take
  `Query(filter): Query<ListXQuery>, Query(page): Query<PageParams>` and return
  `Page<T>`. Never put `page`/`limit` on a filter struct, and never
  `#[serde(flatten)]` query params (numbers arrive as strings and fail).
- **Tests.** None inline in `src/`. They live in `tests/<module>/<layer>/<file>.rs`,
  mirroring the source file, and go through the public API. Start from
  `tests/common/fixtures.rs` and change only the fields under test. See
  `docs/architecture/testing.md`.
