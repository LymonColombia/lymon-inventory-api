# Inventory API: guide for the frontend

How to call the inventory API from the LyHost frontend: authentication, the shape of every request and response, and each endpoint available so far, with examples taken from a real run.

Available now: **categories, suppliers, items, locations, stock per item and per location, target quantities, stock templates, operations and movements, restock, counts, and low-stock alerts**.

## 1. Basics

| | |
| --- | --- |
| Base URL | `http://localhost:8080` locally; the deployed URL per environment |
| Prefix | Every endpoint is under `/v1` |
| Format | JSON, `camelCase` keys. Send `Content-Type: application/json` with every body |
| Ids | UUIDs, created by the API. Never send an id when creating |
| Decimals | Money and quantities travel as **strings**: `"3500.00"`, `"5"`. Quantities come back with three decimals (`"1.000"`) |
| Dates | ISO 8601 in UTC: `"2026-12-19T17:25:09.955070Z"` |

### Authentication

Send the user's **LyHost access token**, the same one the frontend already uses with lymon-backend:

```http
Authorization: Bearer <LyHost access token>
```

- The API reads the tenant, the user and their permissions from the token. **Never send `tenantId`, `userId` or the user's email in a body or URL.**
- Refresh tokens and guest tokens are refused (401). When a call answers 401 because the token expired, refresh it with lymon-backend as usual and retry.
- Owners can do everything. Other users need these permissions on their LyHost role (LyHost is adding them):

| Permission | Allows |
| --- | --- |
| `INVENTORY_VIEW` | every `GET` |
| `INVENTORY_MANAGE` | creating, editing and deleting categories, suppliers, items and locations; setting target quantities and managing stock templates |
| `INVENTORY_MOVEMENT_CREATE` | moving stock: posting operations, restocking and counts |

- **Scope.** A role scoped to some properties (`PROPERTY`/`UNIT` scope in LyHost) only sees those properties' locations and everything inside them. A location outside the scope answers **404**, as if it didn't exist. The catalog (categories, suppliers, items) is shared by the whole tenant.

### Responses

Every success has the same envelope:

```json
{ "message": "OK", "data": { … } }
```

- `201` with `"message": "Created"` for something new, `200` otherwise.
- `204` with **no body** for deletes.

Lists put a page in `data`:

```json
{
  "message": "OK",
  "data": {
    "items": [ … ],
    "pagination": { "page": 1, "limit": 20, "total": 41, "totalPages": 3 }
  }
}
```

Page with `?page=` (from 1) and `?limit=` (1 to 100, default 20), next to any filter: `/v1/items?q=agua&page=2&limit=50`.

### Errors

Every error has the same shape. Branch on `code`, show `message`:

```json
{ "statusCode": 409, "code": "ITEM_SKU_TAKEN", "message": "An item with this SKU exists" }
```

| Status | `code` | When |
| --- | --- | --- |
| 400 | `VALIDATION_ERROR` | A field is missing, too long or malformed; a bad id in the URL; a bad page or limit; bad JSON |
| 400 | `DOMAIN_RULE_VIOLATION` | A business rule, e.g. an ASSET can't be sellable. `message` says which |
| 401 | `UNAUTHORIZED` | No token, an expired or invalid token, a refresh or guest token |
| 403 | `FORBIDDEN` | The user lacks the permission (`message` names it) |
| 404 | `…_NOT_FOUND` | `CATEGORY_NOT_FOUND`, `SUPPLIER_NOT_FOUND`, `ITEM_NOT_FOUND`, `LOCATION_NOT_FOUND`: missing, deleted, another tenant's, or outside the user's scope |
| 409 | see each endpoint | Duplicates and rules that block a delete |
| 413 / 415 | `PAYLOAD_TOO_LARGE` / `UNSUPPORTED_MEDIA_TYPE` | Body over 2 MB, or missing `Content-Type: application/json` |
| 500 | `INTERNAL_ERROR` | Unexpected; quote the response's `x-request-id` header when reporting it |

### Editing with PATCH

PATCH changes only the fields you send:

- A field you **leave out** keeps its value.
- A field you send as **`null`** is cleared (only for optional fields, such as `description` or `supplierId`).

```json
{ "description": null }
```

clears the description and leaves everything else as it is.

### Deleting

Deletes are soft: the row disappears from every list and lookup, but its history stays. A name, SKU or NIT that was deleted can be used again.

## 2. Categories

| Method | Path | Permission |
| --- | --- | --- |
| `GET` | `/v1/categories?q=` | VIEW |
| `POST` | `/v1/categories` | MANAGE |
| `PATCH` | `/v1/categories/{id}` | MANAGE |
| `DELETE` | `/v1/categories/{id}` | MANAGE |

**Create**: `name` is required (1 to 100 characters, trimmed), `description` optional (up to 500).

```http
POST /v1/categories
{ "name": "Minibar", "description": "Drinks and snacks" }
```

```json
201
{
  "message": "Created",
  "data": {
    "id": "01a28f56-08c3-745c-afe7-d9fdf55cbceb",
    "name": "Minibar",
    "description": "Drinks and snacks",
    "createdAt": "2026-12-19T17:25:09.955070Z",
    "updatedAt": "2026-12-19T17:25:09.955070Z"
  }
}
```

- `GET /v1/categories?q=mini`: `q` matches anywhere in the name, ignoring case. Sorted by name.
- **409 `CATEGORY_NAME_TAKEN`**: the name exists, ignoring case (`"MINIBAR"` = `"Minibar"`).
- **409 `CATEGORY_HAS_ITEMS`** on delete: move its items to another category first.

## 3. Suppliers

| Method | Path | Permission |
| --- | --- | --- |
| `GET` | `/v1/suppliers?q=` | VIEW |
| `POST` | `/v1/suppliers` | MANAGE |
| `GET` | `/v1/suppliers/{id}` | VIEW |
| `PATCH` | `/v1/suppliers/{id}` | MANAGE |
| `DELETE` | `/v1/suppliers/{id}?unassignItems=true` | MANAGE |
| `GET` | `/v1/suppliers/{id}/items` | VIEW |

**Create**: every field is required.

```http
POST /v1/suppliers
{
  "name": "Acme",
  "contactEmail": "Sales@Acme.co",
  "contactPhone": "3001234567",
  "country": "CO",
  "city": "Medellín",
  "nit": "900123-a"
}
```

```json
201
{
  "message": "Created",
  "data": {
    "id": "01a28f56-093f-762c-829a-b887a39a52fa",
    "name": "Acme",
    "contactEmail": "sales@acme.co",
    "contactPhone": "3001234567",
    "country": "CO",
    "city": "Medellín",
    "nit": "900123-A",
    "createdAt": "2026-12-19T17:25:10.079322Z",
    "updatedAt": "2026-12-19T17:25:10.079322Z"
  }
}
```

- The email is stored lowercased and the NIT uppercased; show what the API returns.
- `contactEmail` must be a real address shape (no spaces, one `@`, a dotted domain), otherwise 400 `VALIDATION_ERROR`.
- `GET /v1/suppliers?q=900123`: `q` matches the name or the NIT.
- **409 `SUPPLIER_NIT_TAKEN`**: the NIT exists in the tenant.
- **Delete**: while items use the supplier, `DELETE /v1/suppliers/{id}` answers **409 `SUPPLIER_HAS_ITEMS`**. Offer the user to delete with `?unassignItems=true`, which removes the supplier from those items first (their `supplier` becomes `null`).
- `GET /v1/suppliers/{id}/items`: the supplier's items, paged, in the item shape below.

## 4. Items

| Method | Path | Permission |
| --- | --- | --- |
| `GET` | `/v1/items` | VIEW |
| `POST` | `/v1/items` | MANAGE |
| `GET` | `/v1/items/{id}` | VIEW |
| `PATCH` | `/v1/items/{id}` | MANAGE |
| `DELETE` | `/v1/items/{id}` | MANAGE |
| `GET` | `/v1/items/{id}/stock` | VIEW |

**Create**

| Field | Required | Notes |
| --- | --- | --- |
| `sku` | yes | up to 64, unique in the tenant |
| `name` | yes | up to 200 |
| `categoryId` | yes | a category of the tenant |
| `kind` | yes | `"CONSUMABLE"` (used up: water, shampoo) or `"ASSET"` (stays: TV, hairdryer) |
| `unit` | yes | free text: `"bottle"`, `"kg"`, `"unidad"` |
| `barcode` | no | up to 64, unique in the tenant |
| `description` | no | up to 2000 |
| `supplierId` | no | a supplier of the tenant |
| `isSellable` | no | default `false`. Only a CONSUMABLE can be sellable |
| `salePrice` | if sellable | string, 0 or more, at most 2 decimals |
| `minStock` | no | string, default `"0"`. Low-stock threshold for the whole tenant; `"0"` means no alert |
| `imageKey` | no | storage key of the product photo |

```http
POST /v1/items
{
  "sku": "AGUA-600",
  "barcode": "7701234",
  "name": "Agua 600ml",
  "categoryId": "01a28f56-08c3-745c-afe7-d9fdf55cbceb",
  "supplierId": "01a28f56-093f-762c-829a-b887a39a52fa",
  "kind": "CONSUMABLE",
  "isSellable": true,
  "salePrice": "3500.00",
  "unit": "bottle",
  "minStock": "5"
}
```

```json
201
{
  "message": "Created",
  "data": {
    "id": "01a28f56-097c-75c1-b0fd-505ee99de4b9",
    "sku": "AGUA-600",
    "barcode": "7701234",
    "name": "Agua 600ml",
    "description": null,
    "category": { "id": "01a28f56-08c3-745c-afe7-d9fdf55cbceb", "name": "Minibar" },
    "supplier": { "id": "01a28f56-093f-762c-829a-b887a39a52fa", "name": "Acme" },
    "kind": "CONSUMABLE",
    "isSellable": true,
    "salePrice": "3500.00",
    "unit": "bottle",
    "minStock": "5",
    "totalStock": "0",
    "lowStock": true,
    "imageKey": null,
    "isActive": true,
    "createdAt": "…",
    "updatedAt": "…"
  }
}
```

- `category` and `supplier` come with their names, so no extra request is needed to show them. `supplier` is `null` when there is none.
- `totalStock` is the item's stock across every location of the tenant. `lowStock` is `true` when `minStock` is above 0 and `totalStock` is at or below it.
- An item has no stock field to set: stock only changes through operations (coming later). A new item starts at `"0"`.

**List filters**, all optional and combinable:

| Query | Meaning |
| --- | --- |
| `q` | anywhere in the name, SKU or barcode, ignoring case |
| `categoryId`, `supplierId` | only items of that category or supplier |
| `kind` | `CONSUMABLE` or `ASSET` |
| `sellable`, `active` | `true` or `false` |
| `lowStock` | `true` for items at or below their threshold |

```http
GET /v1/items?q=agua&kind=CONSUMABLE&sellable=true&lowStock=true
```

**Edit**: any create field, plus `isActive`. For example, remove the supplier and deactivate:

```http
PATCH /v1/items/{id}
{ "supplierId": null, "isActive": false }
```

**Errors**

| Status | `code` | When |
| --- | --- | --- |
| 404 | `CATEGORY_NOT_FOUND` / `SUPPLIER_NOT_FOUND` | the category or supplier doesn't exist in the tenant, or was deleted |
| 409 | `ITEM_SKU_TAKEN` / `ITEM_BARCODE_TAKEN` | the SKU or barcode exists |
| 400 | `DOMAIN_RULE_VIOLATION` | an ASSET marked sellable, or sellable without `salePrice` |
| 409 | `ITEM_HAS_STOCK` | on delete, while the item has stock anywhere. Deactivate it instead (`isActive: false`) |

**Stock per location**: `GET /v1/items/{id}/stock`, paged, only the locations in the user's scope:

```json
{
  "message": "OK",
  "data": {
    "items": [
      {
        "item": { "id": "…", "name": "Agua 600ml" },
        "location": { "id": "…", "name": "Hab 201" },
        "quantity": "3.000",
        "targetQuantity": "4.000",
        "minStock": null,
        "shortage": "1.000",
        "lowStock": false,
        "updatedAt": "…"
      }
    ],
    "pagination": { "page": 1, "limit": 20, "total": 1, "totalPages": 1 }
  }
}
```

`shortage` is how much is missing to reach `targetQuantity`.

## 5. Locations

The places where stock lives: hotels, rooms, rentals, storerooms, bars. They form a tree (a room inside a hotel).

| Method | Path | Permission |
| --- | --- | --- |
| `GET` | `/v1/locations` | VIEW |
| `GET` | `/v1/locations?tree=true` | VIEW |
| `POST` | `/v1/locations` | MANAGE |
| `GET` | `/v1/locations/{id}` | VIEW |
| `PATCH` | `/v1/locations/{id}` | MANAGE |
| `DELETE` | `/v1/locations/{id}` | MANAGE |

Hotels, hotel rooms and vacation rentals are created **by lymon-backend**, in step with LyHost (`PUT /v1/locations/by-ref/...`, section 10). The frontend creates the places LyHost doesn't know about, such as storerooms, laundries and bars.

**Create**

| Field | Required | Notes |
| --- | --- | --- |
| `kind` | yes | `"SITE"` (hotel, building), `"SPACE"` (room, apartment, glamping), `"STORAGE"` (storeroom, laundry, kitchen), `"POINT_OF_SALE"` (bar, restaurant) |
| `name` | yes | up to 120 |
| `parentId` | no | the location it's inside. Leave it out for a top-level location, which needs tenant-wide access |
| `subtype` | no | free text, stored uppercased: `"storeroom"` → `"STOREROOM"` |
| `code` | no | e.g. a room number, `"201"` |
| `restockFromLocationId` | no | where this location is refilled from, e.g. the hotel's storeroom |

```http
POST /v1/locations
{ "kind": "STORAGE", "subtype": "storeroom", "name": "Bodega", "parentId": "01a28f56-0a46-77d8-806e-b6411ba3ff69" }
```

```json
201
{
  "message": "Created",
  "data": {
    "id": "01a28f56-0a84-7013-b3a8-3e8a60221c49",
    "parentId": "01a28f56-0a46-77d8-806e-b6411ba3ff69",
    "kind": "STORAGE",
    "subtype": "STOREROOM",
    "name": "Bodega",
    "code": null,
    "externalRef": null,
    "restockFromLocationId": null,
    "isActive": true,
    "createdAt": "…",
    "updatedAt": "…"
  }
}
```

`externalRef` is set on locations synced from LyHost: `{ "source": "lyhost", "type": "hotel_room", "id": "r201" }`.

**List**

- Flat and paged: `GET /v1/locations?kind=SPACE&q=201&parentId={id}`. `q` matches the name or the code.
- The whole tree, nested and unpaged: `GET /v1/locations?tree=true`. Each node is a location plus `children`:

```json
{
  "message": "OK",
  "data": [
    {
      "id": "…", "name": "Hotel Sol", "kind": "SITE", "…": "…",
      "children": [
        { "id": "…", "name": "Bodega", "kind": "STORAGE", "children": [] },
        { "id": "…", "name": "Hab 201", "kind": "SPACE", "children": [] }
      ]
    }
  ]
}
```

A user scoped to some properties gets only those subtrees.

**Edit**: any create field, plus `isActive`. For example, set where a room is restocked from:

```http
PATCH /v1/locations/{roomId}
{ "restockFromLocationId": "{storeroomId}" }
```

**Errors**

| Status | `code` | When |
| --- | --- | --- |
| 404 | `LOCATION_NOT_FOUND` | the location, its parent or its restock source doesn't exist, or is outside the user's scope |
| 403 | `FORBIDDEN` | placing a location at the top level without tenant-wide access |
| 400 | `DOMAIN_RULE_VIOLATION` | moving a location inside itself or one of its children |
| 409 | `LOCATION_HAS_CHILDREN` | on delete, while locations are inside it |
| 409 | `LOCATION_HAS_STOCK` | on delete, while it holds stock |
| 409 | `LOCATION_IS_RESTOCK_SOURCE` | on delete, while other locations restock from it |

## 6. Operations and movements

Every change of stock is one **operation** with its lines. Stock never changes any other way.

| Method | Path | Permission |
| --- | --- | --- |
| `POST` | `/v1/operations` | MOVE (the service key may post only `SALE`) |
| `GET` | `/v1/operations` | VIEW |
| `GET` | `/v1/operations/{id}` | VIEW |
| `GET` | `/v1/movements` | VIEW |

**Posting an operation**

Send an `Idempotency-Key` header, an operation `type`, and at least one line. An optional `referenceType` and `referenceId` (together, e.g. `"reservation"` and `"881"`) and a `note` say what the movement was for.

| `type` | What it records | Each line sends |
| --- | --- | --- |
| `RECEIPT` | stock arrives | `toLocationId` |
| `ISSUE` | stock leaves and is discarded | `fromLocationId` |
| `TRANSFER` | stock moves between two places | `fromLocationId` and `toLocationId`, different |
| `ADJUSTMENT` | loss, damage or a correction | exactly one of `fromLocationId` (decrease) or `toLocationId` (increase), and a `reason` |
| `SALE` | a guest is charged | `fromLocationId`; the item must be a sellable consumable. `unitPrice` is copied from the item's `salePrice` |
| `INTERNAL_USE` | amenities, cleaning | `fromLocationId`; the item must be a consumable |

A line is `{ "itemId", "quantity", "fromLocationId"?, "toLocationId"?, "unitCost"?, "reason"? }`. `RESTOCK` operations are built by `POST /v1/locations/{id}/restock` (section 7); `COUNT` operations are built by `POST /v1/counts/{id}/post` (section 8).

```http
POST /v1/operations
Idempotency-Key: k1
{ "type": "TRANSFER", "note": "restock Hab 201", "lines": [
  { "itemId": "{toalla}", "quantity": "20", "fromLocationId": "{bodega}", "toLocationId": "{hab201}" },
  { "itemId": "{agua}", "quantity": "10", "fromLocationId": "{bodega}", "toLocationId": "{hab201}" }
] }
```

```json
201
{
  "message": "Created",
  "data": {
    "id": "01a2b0b8-…",
    "type": "TRANSFER",
    "reference": null,
    "note": "restock Hab 201",
    "actor": { "id": "…", "email": "staff@lymon.co" },
    "lines": [
      {
        "id": "01a2b0b8-…", "operationId": "01a2b0b8-…", "operationType": "TRANSFER",
        "type": "TRANSFER", "itemId": "{toalla}", "quantity": "20.000",
        "fromLocationId": "{bodega}", "toLocationId": "{hab201}",
        "unitCost": null, "unitPrice": null, "reason": null, "createdAt": "…"
      }
    ],
    "balances": [
      { "itemId": "{toalla}", "locationId": "{bodega}", "quantity": "40.000" },
      { "itemId": "{toalla}", "locationId": "{hab201}", "quantity": "20.000" }
    ],
    "createdAt": "…"
  }
}
```

`balances` lists the stock of every item and location the operation touched, after the change. An operation applies fully or not at all: if any line would take a location below zero, nothing changes and the answer is 409 `INSUFFICIENT_STOCK` with `details.line` (the 0-based line that failed).

**Repeating a key.** Sending the same `Idempotency-Key` again answers 200 with the first operation and moves no stock. The key is per tenant. `balances` shows the current stock, which may differ from the first answer if stock moved since.

**Errors**

| Status | `code` | When |
| --- | --- | --- |
| 400 | `VALIDATION_ERROR` | unknown `type`, missing or malformed field |
| 400 | `DOMAIN_RULE_VIOLATION` | a line breaks a rule (`details.line`), e.g. a `SALE` of a non-sellable item, or an `ADJUSTMENT` without a reason |
| 403 | `FORBIDDEN` | no `INVENTORY_MOVEMENT_CREATE`; or a service key posting anything but `SALE` |
| 404 | `LOCATION_NOT_FOUND` | a location doesn't exist or is outside the user's scope |
| 409 | `INSUFFICIENT_STOCK` | a line would take a location below zero (`details.line`) |

**Reads**

`GET /v1/operations?type=&referenceType=&referenceId=&from=&to=&page=&limit=` returns a page of operations with their lines, without `balances`. Only operations that touch a location in the user's scope appear; the same rule answers 404 `OPERATION_NOT_FOUND` on `GET /v1/operations/{id}`. `from` and `to` are ISO 8601 timestamps.

`GET /v1/movements?itemId=&locationId=&type=&from=&to=&page=&limit=` returns the ledger lines themselves, newest first. `locationId` matches a movement into or out of that location.

```json
{
  "message": "OK",
  "data": {
    "items": [
      {
        "id": "01a2b0b8-…",
        "operationId": "01a2b0b8-…",
        "operationType": "SALE",
        "type": "SALE",
        "itemId": "{agua}",
        "quantity": "1.000",
        "fromLocationId": "{hab201}",
        "toLocationId": null,
        "unitCost": null,
        "unitPrice": "3500.00",
        "reason": null,
        "createdAt": "…"
      }
    ],
    "pagination": { "page": 1, "limit": 20, "total": 1, "totalPages": 1 }
  }
}
```

## 7. Targets, stock templates and restock

Targets and `minStock` live on each location's stock level. They never change `quantity`; only operations do.

| Method | Path | Permission |
| --- | --- | --- |
| `GET` | `/v1/locations/{id}/stock?includeDescendants=` | VIEW |
| `PUT` | `/v1/locations/{id}/targets` | MANAGE |
| `GET` | `/v1/stock-templates` | VIEW |
| `POST` | `/v1/stock-templates` | MANAGE |
| `POST` | `/v1/stock-templates/{id}/apply` | MANAGE |
| `GET` | `/v1/locations/{id}/restock-preview` | VIEW |
| `POST` | `/v1/locations/{id}/restock` | MOVE |

**Location stock**

`GET /v1/locations/{id}/stock` pages the levels at one location, sorted by item name. With `includeDescendants=true` it adds up the stock of the location and everything inside it per item: `quantity` and `targetQuantity` are summed, `minStock` is `null`, `updatedAt` is the latest write, and `location` is the queried location. A scoped caller only sees locations in scope; a missing or out-of-scope location answers 404 `LOCATION_NOT_FOUND`.

**Targets**

`PUT /v1/locations/{id}/targets` sets the thresholds for one or more items:

```http
PUT /v1/locations/{roomId}/targets
{ "lines": [
  { "itemId": "{toalla}", "targetQuantity": "5", "minStock": "1" },
  { "itemId": "{agua}", "targetQuantity": "4", "minStock": null }
] }
```

`targetQuantity` and `minStock` are optional: send `null` (or leave the field out) to clear one. `quantity` is untouched; a missing level is created with quantity 0. It answers the resulting levels, sorted by item name and id. Unchanged lines write nothing and add no audit row. Errors: 400 `DOMAIN_RULE_VIOLATION` for empty lines, a repeated item or an unknown item (`details.line`); 400 `VALIDATION_ERROR` for negative or malformed quantities; 404 `LOCATION_NOT_FOUND` outside scope.

**Stock templates**

A template is a reusable set of item targets, such as "Standard room".

```http
POST /v1/stock-templates
{ "name": "Standard room", "description": "Towels and water", "items": [
  { "itemId": "{toalla}", "targetQuantity": "4" },
  { "itemId": "{agua}", "targetQuantity": "2" }
] }
```

It answers 201 with `{ id, name, description, items: [{ itemId, targetQuantity }], createdAt, updatedAt }`; a duplicate name, ignoring case, answers 409 `STOCK_TEMPLATE_NAME_TAKEN`. At least one item is required; unknowns answer 400 `DOMAIN_RULE_VIOLATION` with `details.line`.

`GET /v1/stock-templates` pages by name. `POST /v1/stock-templates/{id}/apply` takes `{ "locationIds": ["…"] }` and copies each item's `targetQuantity` to every location in the caller's scope, preserving `quantity` and `minStock` (repeated ids are applied once). It answers the resulting levels, sorted by location name, location id, item name and item id. A missing template answers 404 `STOCK_TEMPLATE_NOT_FOUND`; a location outside scope or missing answers 404 `LOCATION_NOT_FOUND`.

**Restock preview**

`GET /v1/locations/{id}/restock-preview` writes nothing. It answers the destination and its source, and one line for every item whose `targetQuantity` is above `quantity`:

```json
{
  "message": "OK",
  "data": {
    "location": { "id": "…", "name": "Hab 201" },
    "source": { "id": "…", "name": "Bodega" },
    "lines": [
      { "item": { "id": "…", "name": "Toalla" }, "quantity": "1.000", "targetQuantity": "5.000",
        "shortage": "4.000", "available": "40.000", "toMove": "4.000" },
      { "item": { "id": "…", "name": "Agua" }, "quantity": "1.000", "targetQuantity": "5.000",
        "shortage": "4.000", "available": "0", "toMove": "0" }
    ]
  }
}
```

`shortage` is `targetQuantity - quantity`; `available` is what the source holds; `toMove` is `min(shortage, available)`. Lines with `toMove: "0"` are still listed. The source is `restockFromLocationId` if set, else the parent; `POST /restock` can send `{ "sourceLocationId": "…" }` to override it. No source, or the destination as its own source, answers 400 `DOMAIN_RULE_VIOLATION`. A missing or out-of-scope destination or source answers 404 `LOCATION_NOT_FOUND`.

**Restock**

`POST /v1/locations/{id}/restock` uses the same source rules and sends an `Idempotency-Key`. It moves only lines with `toMove > 0` as a `RESTOCK` operation (each line a `TRANSFER` from source to destination), leaving the rest. `201` answers `{ operation, lines }`; `operation` carries the moved lines and `balances`, and `lines` is the preview after the move. When nothing can move it answers `200` with `operation: null` and the same lines, writing no operation or movement and claiming no key. Repeating a key returns the stored operation with `200`; a key used by another operation type answers 409 `IDEMPOTENCY_KEY_TAKEN`. Restock writes no audit row: the operation and its movements are the record.

## 8. Counts

Counts are physical counts of one location: open a count with the expected quantities (the current positive stock), record the counted quantities, then post or cancel it.

| Method | Path | Permission |
| --- | --- | --- |
| `POST` | `/v1/counts` | MOVE |
| `GET` | `/v1/counts` | VIEW |
| `GET` | `/v1/counts/{id}` | VIEW |
| `PUT` | `/v1/counts/{id}/lines` | MOVE |
| `POST` | `/v1/counts/{id}/post` | MOVE |
| `POST` | `/v1/counts/{id}/cancel` | MOVE |

**Open**: `POST /v1/counts` takes `{ "locationId": "…" }` and answers 201 with a count in status `OPEN`. The expected quantities are the current positive stock of the location: only rows with a quantity above 0 become lines, and a location without stock gives an empty `lines` array. A duplicate open on a location answers **409 `COUNT_ALREADY_OPEN`**; a missing or out-of-scope location answers 404 `LOCATION_NOT_FOUND`.

```http
POST /v1/counts
{ "locationId": "{roomId}" }
```

**List and get**: `GET /v1/counts` takes `locationId` and `status` filters plus the page (`?page=`, `?limit=`), ordered by `created_at` descending then id, and includes each count's lines. `GET /v1/counts/{id}` answers one count with its lines. A count is visible when its location is in the caller's scope; a missing or out-of-scope count answers 404 `COUNT_NOT_FOUND`.

**Record lines**: `PUT /v1/counts/{id}/lines` takes `{ "lines": [{ "itemId": "…", "countedQty": "2.000" }] }`. Each item's `expectedQty` becomes its current on-hand quantity in the same transaction, so a movement before counting is not taken off twice. An item that was not expected is added with `expectedQty: "0"`. A line's `difference` is `countedQty - expectedQty`, once counted. Empty lines, a repeated item or an unknown item answer 400 `DOMAIN_RULE_VIOLATION` with `details.line`; negative or too many decimals answer 400 `VALIDATION_ERROR`. A count that is not open answers 400 `DOMAIN_RULE_VIOLATION`. An unchanged request writes nothing and adds no audit row.

**Post**: `POST /v1/counts/{id}/post` answers 200 with `{ operationId, adjustments }`. `delta` is the signed `countedQty - expectedQty`, and only non-zero differences are listed, each with `item: { id, name }`. When nothing differed, `operationId` is null, no operation or movement is created, and the count is marked `POSTED` with `postedAt`. Otherwise one `COUNT` operation is created with `ADJUSTMENT` lines (each with `reason: "count"`) and applied to the stock, so `stock_levels` move by the delta; the count is posted with its `operationId` and `postedAt`. A count that is not open answers 400 `DOMAIN_RULE_VIOLATION`; a missing or out-of-scope count answers 404 `COUNT_NOT_FOUND`.

**Cancel**: `POST /v1/counts/{id}/cancel` answers 200 with the count in status `CANCELLED`. The lines are frozen: recording lines on a cancelled count answers 400 `DOMAIN_RULE_VIOLATION`. Cancelling twice also answers 400 `DOMAIN_RULE_VIOLATION`; a missing or out-of-scope count answers 404 `COUNT_NOT_FOUND`.

Every write adds one audit row for the count (entity `STOCK_COUNT`): `STOCK_COUNT_OPENED`, `STOCK_COUNT_LINES_RECORDED`, `STOCK_COUNT_POSTED` and `STOCK_COUNT_CANCELLED`, with the changed fields only.

## 9. Low-stock alerts

`GET /v1/alerts/low-stock` lists the stock levels in each location that reached their own low-stock threshold. It requires View.

A level is listed when its `minStock` is set and its `quantity` is at or below it. Levels without a threshold, above their threshold, or in deleted locations or items are left out. It takes an optional `locationId` to filter one location, plus the page (`?page=`, `?limit=`); results are ordered by location name, location id, item name and item id. A missing, deleted or out-of-scope `locationId` answers 404 `LOCATION_NOT_FOUND`, and the list is limited to locations in the caller's scope.

Each row is a `StockLevelResponse`: `item: { id, name }`, `location: { id, name }`, `quantity`, `targetQuantity`, `minStock`, `shortage` and `lowStock` (`true` for every alert row):

```http
GET /v1/alerts/low-stock?locationId={roomId}&page=1&limit=20
```

```json
{
  "message": "OK",
  "data": {
    "items": [
      {
        "item": { "id": "{agua}", "name": "Agua 600ml" },
        "location": { "id": "{roomId}", "name": "Hab 201" },
        "quantity": "1.000",
        "targetQuantity": "4.000",
        "minStock": "2.000",
        "shortage": "3.000",
        "lowStock": true,
        "updatedAt": "2026-12-19T17:25:09.955070Z"
      }
    ],
    "pagination": { "page": 1, "limit": 20, "total": 1, "totalPages": 1 }
  }
}
```

These are **per-location** thresholds (`stock_levels.min_stock`, set with `PUT /v1/locations/{id}/targets`). The item's own `minStock` compares with its total across every location and drives `lowStock` on `/v1/items`.

**Outbox webhook.** When an operation, restock or count post moves stock from above a threshold to at or below it, the API records a `LOW_STOCK_CROSSED` event in the same transaction: one with `threshold: "LOCATION"` (plus `locationId`) for a level threshold and one with `threshold: "ITEM_TOTAL"` for an item with `minStock` above 0, each with `itemId`, `quantity` and `minStock` as decimal strings. Moving above the threshold, replays and failed operations emit nothing. A transfer leaves the item total unchanged, so it can only cross a location threshold at the source. If `LYHOST_WEBHOOK_URL` and `LYHOST_WEBHOOK_SECRET` are set, a background dispatcher POSTs each pending event to the URL as `{ eventId, type, tenantId, occurredAt, data }` with `X-Signature` set to the lowercase hex HMAC-SHA256 of the raw body using the secret. 2xx marks it delivered; 4xx other than 408 and 429 is rejected immediately; other failures retry with 2, 4, 8… second backoff capped at one hour, giving up after 20 attempts.

## 10. For lymon-backend: service calls

lymon-backend calls the API on behalf of a user, with a shared key instead of a token. The frontend never uses this.

```http
X-Service-Key: <SERVICE_KEY of the inventory API>
X-Tenant-Id: <tenant uuid>
X-Actor-Id: <LyHost user uuid the call is made for>
X-Actor-Email: <that user's email>
```

It can call every endpoint, tenant-wide, and the audit log records the user named in the headers; at `POST /v1/operations` it may post only `SALE` operations (guest charges). Its main use now is keeping locations in step with LyHost:

```http
PUT /v1/locations/by-ref/lyhost/hotel/{hotelId}
{ "kind": "SITE", "subtype": "hotel", "name": "Hotel Sol" }

PUT /v1/locations/by-ref/lyhost/hotel_room/{roomId}
{
  "kind": "SPACE", "subtype": "room", "name": "Hab 201", "code": "201",
  "parentRef": { "source": "lyhost", "type": "hotel", "id": "{hotelId}" }
}
```

- `201` the first time a ref is sent, `200` when it updates an existing location (same id).
- The parent comes from `parentRef` (its LyHost ref) or `parentId`, not both (400). An unknown `parentRef` answers 404 `LOCATION_NOT_FOUND`, so sync the parent first.

## 11. Trying it locally

```bash
export DATABASE_URL=postgres://inventory:inventory@localhost:5434/inventory
docker compose up -d && cargo sqlx migrate run
LYHOST_JWT_SECRET=dev-secret SERVICE_KEY=dev-key cargo run
```

Set both `LYHOST_WEBHOOK_URL` and `LYHOST_WEBHOOK_SECRET` to enable the outbox dispatcher; leave both unset (or blank) to keep it off.

Then call it with a LyHost token signed with `dev-secret`, or with the service-key headers above (`X-Service-Key: dev-key` and any tenant and actor UUIDs). `GET /health` needs no auth.
