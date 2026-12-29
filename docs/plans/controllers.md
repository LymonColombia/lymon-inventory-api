# Plan: controllers for every inventory endpoint

Branch: `create-the-controllers-for-the-api`.

In this crate the "controllers" are the Axum handlers in each module's `routes/` folder. A handler is thin: it extracts the request, checks the permission, calls a service (writes) or a repo (reads), and wraps the result in the response envelope. So each endpoint needs its handler, the service function behind it, and the repo queries behind that. This plan covers all three, plus the shared foundation they stand on, which doesn't exist yet.

Sources: the DTOs already in `src/*/models/*_dto.rs`, `docs/architecture/data-model-and-flows.md`, and the original API plan.

## 1. Where the code stands

| Piece | State |
| --- | --- |
| Models and DTOs for every module | Done (PR 2), with tests |
| Migrations (7) | Done |
| `main.rs` | Empty `fn main() {}` |
| `app.rs`, `config.rs` | Empty files |
| `shared/auth.rs`, `scope.rs`, `response.rs`, `audit.rs` | Empty files |
| `shared/error.rs` | `DomainError` only; no `AppError` or HTTP mapping |
| `shared/pagination.rs` | Done: `PageParams`, `PageRequest`, `Page<T>` |
| `repos/`, `services/`, `routes/` in every module | Empty files |

## 2. Foundation (before any endpoint)

Every handler depends on these, so they come first, in one step.

| File | What it holds |
| --- | --- |
| `config.rs` | `Config` read once from the environment: `DATABASE_URL`, `PORT`, `LYHOST_JWT_SECRET`, `SERVICE_KEY`, `CORS_ORIGINS`, and the webhook pair `LYHOST_WEBHOOK_URL` / `LYHOST_WEBHOOK_SECRET` (both or neither). Fails at startup on a missing or invalid value. |
| `app.rs` | `AppState { pool: PgPool, config: Arc<Config> }` and `router(state) -> Router`, which nests each module's router under `/v1`. Tests build the app through this same function. |
| `main.rs` | Load `.env`, tracing (JSON in production), `PgPool`, `sqlx::migrate!()`, `tower-http` request-id, trace and CORS layers, serve, graceful shutdown on SIGTERM. |
| `shared/error.rs` | `AppError`: `Unauthorized`, `Forbidden`, `Validation`, `Domain(DomainError)`, `NotFound(code)`, `Conflict(code)`, `InsufficientStock { line }`, `Internal`. `IntoResponse` writes `{statusCode, code, message, details?}`. `From<sqlx::Error>` maps unique violations (`23505`) to 409 with a code chosen by constraint name, `RowNotFound` to 404, and everything else to 500 without leaking SQL. |
| `shared/extract.rs` (new) | `Json`, `Query` and `Path` wrappers whose rejection is `AppError::Validation`, so a bad UUID or a missing field answers 400 `VALIDATION_ERROR` in our shape, not Axum's plain text. |
| `shared/response.rs` | `ApiResponse<T> { message, data }` with `ok(data)`, `created(data)` (201) and `no_content()`. Lists return `ApiResponse<Page<T>>`. |
| `shared/auth.rs` | `Principal` extractor. Either a LyHost access JWT (HS256, `exp` checked; guest and refresh tokens rejected) or the service key (`X-Service-Key` with `X-Tenant-Id`, `X-Actor-Id`, `X-Actor-Email`). Gives `tenant_id`, `actor`, `permissions`, and the raw scope. `principal.require(Permission::Manage)?` returns 403. |
| `shared/scope.rs` | Turns the principal's scope into the set of allowed location ids (recursive query over `locations`). Owners and TENANT scope see everything. `scope.check(location_id)?` returns 404 outside it. |
| `shared/audit.rs` | `audit::record(tx, principal, action, entity, before, after)`: one `audit_log` row in the caller's transaction. |
| `GET /health`, `GET /ready` | Liveness, and readiness with a `SELECT 1`. No auth. |
| Test harness | `tests/common/app.rs`: build the router on a `#[sqlx::test]` pool; sign test JWTs with a test secret; send requests with `tower::ServiceExt::oneshot`. Dev dependencies: `tower`, `http-body-util`. |

`sqlx::query!` checks SQL against the schema at build time, so builds need `DATABASE_URL` or the committed `.sqlx/` offline data (`cargo sqlx prepare`). CI builds with `SQLX_OFFLINE=true`.

## 3. Endpoints

Permissions: **View** = `INVENTORY_VIEW`, **Manage** = `INVENTORY_MANAGE`, **Move** = `INVENTORY_MOVEMENT_CREATE`, **S** = service key. `Manage` and `Move` include `View`, and owners hold all three tenant-wide. "Scoped" means a location outside the user's scope answers 404.

### Permissions in LyHost

The API grants access only through these three permissions; no other LyHost permission (`PROPERTY_EDIT`, `UNIT_VIEW`...) counts here. Until LyHost puts them in the token, only tenant owners can use the API. **Request for the LyHost team** (`lymon-backend`, `src/domain/role/value-objects/permission.vo.ts`):

```ts
  // --- Inventory ---
  INVENTORY_VIEW = 'INVENTORY_VIEW',
  INVENTORY_MANAGE = 'INVENTORY_MANAGE',
  INVENTORY_MOVEMENT_CREATE = 'INVENTORY_MOVEMENT_CREATE',
```

| Permission | Allows | Add to |
| --- | --- | --- |
| `INVENTORY_VIEW` | every read: catalog, stock, history, counts, alerts | `ADMIN_PERMISSIONS`, `STAFF_PERMISSIONS` |
| `INVENTORY_MANAGE` | setup: items, categories, suppliers, locations, target quantities, stock templates, deletes | `ADMIN_PERMISSIONS` |
| `INVENTORY_MOVEMENT_CREATE` | moving stock: receipts, transfers, adjustments, sales, internal use, restock, counts | `ADMIN_PERMISSIONS`, `STAFF_PERMISSIONS` |

- Owners get all three automatically through `ALL_PERMISSIONS`.
- Existing custom roles need the permissions added, and users get them in their token at their next login.
- `INVENTORY_MANAGE` and `INVENTORY_MOVEMENT_CREATE` each include viewing here, so a role doesn't need `INVENTORY_VIEW` next to them, though listing it is harmless.
- Each permission applies in the scope of the role assignment that carries it (`TENANT`, or `PROPERTY`/`UNIT` with `resourceIds`).
- Also add `typ: 'access'` or `typ: 'refresh'` to the token payload (`generateAccesToken` / `generateRefreshToken` in `jwt.service.ts`). Until then, the API tells refresh tokens apart by their 7-day lifetime, which would break if access tokens ever lived longer than 16 minutes.

### 3.1 Catalog (`src/catalog/`, tenant-wide, not scoped)

| Method and path | Perm | Request → response | Notes |
| --- | --- | --- | --- |
| `GET /v1/categories` | View | `ListCategoriesQuery` + `PageParams` → `Page<CategoryResponse>` | |
| `POST /v1/categories` | Manage | `CreateCategoryRequest` → 201 `CategoryResponse` | 409 `CATEGORY_NAME_TAKEN`; audit |
| `PATCH /v1/categories/{id}` | Manage | `UpdateCategoryRequest` → `CategoryResponse` | audit |
| `DELETE /v1/categories/{id}` | Manage | → 204 | 409 `CATEGORY_HAS_ITEMS`; soft delete; audit |
| `GET /v1/suppliers` | View | `ListSuppliersQuery` + `PageParams` → `Page<SupplierResponse>` | |
| `POST /v1/suppliers` | Manage | `CreateSupplierRequest` → 201 `SupplierResponse` | 409 `SUPPLIER_NIT_TAKEN`; audit |
| `GET /v1/suppliers/{id}` | View | → `SupplierResponse` | |
| `PATCH /v1/suppliers/{id}` | Manage | `UpdateSupplierRequest` → `SupplierResponse` | audit |
| `DELETE /v1/suppliers/{id}` | Manage | `DeleteSupplierQuery` → 204 | 409 `SUPPLIER_HAS_ITEMS` unless `unassignItems=true`; audit |
| `GET /v1/suppliers/{id}/items` | View | `PageParams` → `Page<ItemResponse>` | |
| `GET /v1/items` | View | `ListItemsQuery` + `PageParams` → `Page<ItemResponse>` | `q` on name, SKU, barcode; `lowStock` uses the tenant total |
| `POST /v1/items` | Manage | `CreateItemRequest` → 201 `ItemResponse` | category and supplier must be in the tenant (404); 409 `ITEM_SKU_TAKEN`, `ITEM_BARCODE_TAKEN`; audit |
| `GET /v1/items/{id}` | View | → `ItemResponse` | with `totalStock`, `lowStock` |
| `PATCH /v1/items/{id}` | Manage | `UpdateItemRequest` → `ItemResponse` | audit |
| `DELETE /v1/items/{id}` | Manage | → 204 | 409 `ITEM_HAS_STOCK` while the total is above 0; audit |
| `GET /v1/items/{id}/stock` | View | `PageParams` → `Page<StockLevelResponse>` | only locations in scope |

### 3.2 Locations (`src/locations/`, scoped)

| Method and path | Perm | Request → response | Notes |
| --- | --- | --- | --- |
| `GET /v1/locations` | View | `ListLocationsQuery` + `PageParams` → `Page<LocationResponse>`, or `Vec<LocationTreeNode>` with `tree=true` | |
| `POST /v1/locations` | Manage | `CreateLocationRequest` → 201 `LocationResponse` | parent in scope; no cycles; audit |
| `GET /v1/locations/{id}` | View | → `LocationResponse` | |
| `PATCH /v1/locations/{id}` | Manage | `UpdateLocationRequest` → `LocationResponse` | moving under its own subtree → 400; audit |
| `DELETE /v1/locations/{id}` | Manage | → 204 | 409 `LOCATION_HAS_STOCK`, `LOCATION_HAS_CHILDREN`; audit |
| `PUT /v1/locations/by-ref/{source}/{type}/{externalId}` | S or Manage | `UpsertLocationByRefRequest` → `LocationResponse` (201 on insert, 200 on update) | `parentRef` resolved in the tenant; upsert on the external ref |
| `GET /v1/locations/{id}/stock` | View | `LocationStockQuery` + `PageParams` → `Page<StockLevelResponse>` | `includeDescendants` sums the subtree |
| `PUT /v1/locations/{id}/targets` | Manage | `SetTargetsRequest` → `Vec<StockLevelResponse>` | upserts targets and thresholds, never `quantity`; audit |
| `GET /v1/stock-templates` | View | `PageParams` → `Page<StockTemplateResponse>` | |
| `POST /v1/stock-templates` | Manage | `CreateStockTemplateRequest` → 201 `StockTemplateResponse` | audit |
| `POST /v1/stock-templates/{id}/apply` | Manage | `ApplyStockTemplateRequest` → `Vec<StockLevelResponse>` | every location in scope; audit |

### 3.3 Stock (`src/stock/`, scoped)

| Method and path | Perm | Request → response | Notes |
| --- | --- | --- | --- |
| `POST /v1/operations` | Move, or S for SALE | `PostOperationRequest` + `Idempotency-Key` → 201 `OperationResponse` with balances | the core transaction (§6.2 of the data-model doc); 409 `INSUFFICIENT_STOCK` with the line; a repeated key returns the first operation with 200 |
| `GET /v1/operations` | View | `ListOperationsQuery` + `PageParams` → `Page<OperationResponse>` | only operations touching locations in scope |
| `GET /v1/operations/{id}` | View | → `OperationResponse` | |
| `GET /v1/movements` | View | `ListMovementsQuery` + `PageParams` → `Page<MovementResponse>` | |
| `GET /v1/locations/{id}/restock-preview` | View | → `RestockPreviewResponse` | nothing is written |
| `POST /v1/locations/{id}/restock` | Move | `RestockRequest` + `Idempotency-Key` → `RestockResponse` | one RESTOCK operation with what can move, plus what's missing |
| `GET /v1/alerts/low-stock` | View | `LowStockQuery` + `PageParams` → `Page<StockLevelResponse>` | per-location thresholds |

### 3.4 Counts (`src/counts/`, scoped)

| Method and path | Perm | Request → response | Notes |
| --- | --- | --- | --- |
| `POST /v1/counts` | Move | `OpenCountRequest` → 201 `CountResponse` | 409 `COUNT_ALREADY_OPEN` for the location |
| `GET /v1/counts` | View | `ListCountsQuery` + `PageParams` → `Page<CountResponse>` | |
| `GET /v1/counts/{id}` | View | → `CountResponse` | |
| `PUT /v1/counts/{id}/lines` | Move | `RecordCountLinesRequest` → `CountResponse` | reads `stock_levels` in the same transaction as the update (§6.4) |
| `POST /v1/counts/{id}/post` | Move | → `PostCountResponse` (new: `operationId`, adjustments) | posts the COUNT operation through `stock::repos` in the same transaction |
| `POST /v1/counts/{id}/cancel` | Move | → `CountResponse` | |

**Total: 42 endpoints**: 16 catalog, 11 locations, 7 stock, 6 counts, 2 health. `GET /docs` is added once OpenAPI lands.

### 3.5 DTOs still missing

Most shapes exist. These are new:

- `PostCountResponse { operationId, adjustments: [{ item, delta }] }`.
- Balances on the operation response (`[{ itemId, locationId, quantity }]`): add them to `OperationResponse`, or wrap it in `PostOperationResponse`.
- A summary shape for `GET /v1/operations` if returning every line per row is too heavy.

## 4. How one module is built

The same pattern in every module, shown for categories:

```rust
// routes/category.rs
pub fn router() -> Router<AppState> {
    Router::new()
        .route("/categories", get(list).post(create))
        .route("/categories/{id}", patch(update).delete(remove))
}

async fn create(
    State(state): State<AppState>,
    principal: Principal,
    Json(body): Json<CreateCategoryRequest>,
) -> Result<ApiResponse<CategoryResponse>, AppError> {
    principal.require(Permission::Manage)?;
    let category = services::category::create(&state.pool, &principal, body.into()).await?;
    Ok(ApiResponse::created(category.into()))
}
```

- **Service:** opens the transaction, applies the model rule (`Category::create`), calls the repo, writes the audit row, commits, and returns the domain type.
- **Repo:** plain functions over `&mut PgConnection` with `sqlx::query_as!`. They're plain functions rather than structs, so a service can run several of them in one transaction.

## 5. Order of work

**Step 8 is done** (low-stock alerts and the outbox dispatcher). `GET /v1/alerts/low-stock` pages the levels whose own threshold is set and at or below (`minStock` not null and `quantity <= minStock`), joining item and location names, excluding deleted items and locations, scoped to the caller's reach. It takes an optional `locationId` (a missing, deleted or out-of-scope location answers 404 `LOCATION_NOT_FOUND`) and requires View. `LOW_STOCK_CROSSED` rows are written in the stock transaction from the shared `apply_operation` path, so operations, restock and count posts all report crossings: a threshold fires only when a quantity falls from above it to at or below it, once per touched location (level `minStock` set) and once per touched item total (`items.min_stock` above 0), so a crossing of both emits two events. Payloads carry `threshold` (`LOCATION` with `locationId`, or `ITEM_TOTAL`), `itemId`, `quantity` and `minStock` as decimal strings; increases, replays and rolled-back operations emit nothing (a transfer leaves the item total unchanged, so it can only cross a location threshold at the source). The outbox repo inserts events and locks due pending batches (50, `FOR UPDATE SKIP LOCKED`). When both `LYHOST_WEBHOOK_URL` and `LYHOST_WEBHOOK_SECRET` are set, a background task in `main.rs` polls every 5 seconds and POSTs each event's `WebhookEvent` envelope with `X-Signature: HMAC-SHA256(payload)` (lowercase hex of the raw body); 2xx marks it delivered, 4xx other than 408/429 is rejected at once, and other failures retry with the model's 2, 4, 8… backoff up to one hour and give up after 20 attempts. Missing or blank pairs leave the dispatcher off.

**Step 7 is done** (counts). `POST /v1/counts` opens a count at a location: the location is locked for the transaction, the reach is checked, and the current positive stock of the location becomes the expected quantities; zero rows are not lines, and a duplicate open on a location answers 409 `COUNT_ALREADY_OPEN`. `GET /v1/counts` and `GET /v1/counts/{id}` list and show a count with its lines, scoped. `PUT /v1/counts/{id}/lines` locks the count row and the stock rows of the requested items at the count's location, then records each line from the current on-hand in the same transaction, so a movement before counting is not taken off twice; only changed lines are upserted, and an unchanged request writes nothing and no audit. `POST /v1/counts/{id}/post` applies the counted differences as one COUNT operation (ADJUSTMENT lines, reason `count`) through the stock services in the same transaction, or just marks the count posted when nothing differed; `POST /v1/counts/{id}/cancel` freezes the lines. Every write audits the count with `audit::snapshot` and `audit::changes`; the ledger for operations and movements is the record for post.

**Step 6 is done** (targets, stock templates and restock). `GET /v1/locations/{id}/stock` pages one location's levels and, with `includeDescendants=true`, sums `quantity` and `targetQuantity` over the subtree per item (`minStock` is null, `updatedAt` is the latest, `location` is the queried location). `PUT /v1/locations/{id}/targets` validates lines, items and repeats before locking the location and its levels; it upserts thresholds only, so `quantity` is untouched and new rows start at 0. Changed or new levels write `STOCK_LEVEL_TARGETS_SET` audit rows with entity `StockLevel` and the location id as entity id, using `audit::changes`; unchanged lines write and audit nothing. Stock templates are tenant-wide: create needs at least one known item, audits `STOCK_TEMPLATE_CREATED`, and a duplicate name answers 409 `STOCK_TEMPLATE_NAME_TAKEN`; apply dedupes and locks locations in id order, copies only `targetQuantity`, preserves `quantity` and `minStock`, and audits changed levels the same way. Restock resolves its source from the request, then `restock_from_location_id`, then the parent; the preview lists every shortage, including lines the source cannot cover. `POST /restock` runs in one transaction: it share-locks both locations, locks the shortage items' stock rows at destination and source in `(item_id, location_id)` order, recomputes the lines, then writes the `to_move > 0` lines as a `RESTOCK` operation through the same stock update as operations. Replays answer the stored operation after the same reach check (a non-RESTOCK key answers 409 `IDEMPOTENCY_KEY_TAKEN`); when nothing can move it answers 200 with `operation: null`, writes no operation or movement and claims no key. Restock writes no audit row. Low-stock alerts and `LOW_STOCK_CROSSED` stay in step 8.

**Step 5 is done** (operations and movements). `POST /v1/operations` claims the `Idempotency-Key` on the operation header before any stock moves, so a racing duplicate cannot half-apply; a repeated key answers 200 with the stored operation (the same rows a replay reads, while balances are the current levels of the pairs it touched). Balances ride on `OperationResponse` and are left out of the reads. A line's decrement only updates `stock_levels` while `quantity >= q`, in `(item, location)` order, and the stock rows are the only locks the transaction takes. A transfer is one movement row carrying both sides. Only `Move` may post, except the service key, which may post only `SALE`. No `audit_log` row: the append-only ledger is the record, and the audit entity check has no `OPERATION`. `RESTOCK` and `COUNT` are accepted here as plain types until steps 6 and 7 add their builders; the low-stock check and `LOW_STOCK_CROSSED` event stay in step 8.

**Step 4 is done** (locations, scope, service key). `Scope` resolves to a `Reach` (the granted LyHost properties and units, matched by `external_source = 'lyhost'` and `external_id`, plus their subtrees) in `locations::repos::location::reach`; a location outside it answers 404 `LOCATION_NOT_FOUND`. Placing a location at the top level needs tenant-wide access (403 otherwise). Deletes are refused while the location has children (`LOCATION_HAS_CHILDREN`), stock (`LOCATION_HAS_STOCK`) or locations restocking from it (`LOCATION_IS_RESTOCK_SOURCE`). The service key (`SERVICE_KEY`, off when unset) gives the LyHost backend every permission tenant-wide. `GET /v1/items/{id}/stock` landed here; `GET /v1/locations/{id}/stock` moves to step 6 with the targets.

**Step 3 is done** (items, and `GET /v1/suppliers/{id}/items`). `GET /v1/items/{id}/stock` moved to step 4, since it is filtered by location scope. Item responses carry `totalStock` and `lowStock`; `lowStock` needs a threshold (`minStock` above 0), so a new item with the default 0 is never flagged. `imageUrl` waits for image storage; responses carry `imageKey` meanwhile.

**Step 2 is done** (categories and suppliers). `GET /v1/suppliers/{id}/items` moved to step 3, since it returns items. Field validation now answers `VALIDATION_ERROR`, and business rules `DOMAIN_RULE_VIOLATION` (`DomainError::Invalid` vs `Rule`).

**Step 1 is done.** Two pieces moved to step 4, where they are first needed: resolving a `Scope` to location ids (the type and the token parsing are in place) and the service-key login. The client IP is not yet recorded in `audit_log`. Unknown routes answer 404 `ROUTE_NOT_FOUND` in the error shape.

Each step ends with `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`, including HTTP tests for its endpoints.

1. **Foundation** (section 2), plus `/health` and `/ready`.
2. **Categories and suppliers**: smallest CRUD; proves the error mapping, pagination, audit and test harness.
3. **Items**: filters, `lowStock`, the delete rule.
4. **Locations**: tree, by-ref upsert, scope resolution (the first scoped module).
5. **Operations and movements**: the core transaction; 50 parallel OUT operations never go negative; idempotent replay.
6. **Targets, stock templates, restock**, including the preview.
7. **Counts**: open, record, post, cancel.
8. **Low-stock alerts and the outbox dispatcher** (background task, HMAC-signed webhook). Needs the `reqwest`, `hmac` and `sha2` dependencies.
9. **OpenAPI at `/docs`** (`utoipa`) and the README for the LyHost integration.

## 6. Decisions to confirm

1. **One PR or one per step.** I recommend this branch carry steps 1 and 2 as the first PR, then one PR per step. 42 endpoints in one PR would be too big to review well, by people or by CodeRabbit.
2. **Service key now or later.** It's only needed for the LyHost backend (location sync, guest SALE). I recommend building the JWT path in step 1 and the service key in step 4, with the by-ref sync.
3. **Permissions.** Decided: no mapping from `PROPERTY_*`. The API accepts only the three `INVENTORY_*` permissions, which LyHost adds to its token (see "Permissions in LyHost").
4. **OpenAPI timing.** Step 9 as planned, or annotate each handler with `utoipa` as it's written. Doing it as we go avoids a big pass at the end, at the cost of an extra derive on each DTO.
