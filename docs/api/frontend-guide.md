# Inventory API: guide for the frontend

How to call the inventory API from the LyHost frontend: authentication, the shape of every request and response, and each endpoint available so far, with examples taken from a real run.

Available now: **categories, suppliers, items, locations, and stock per item**. Operations (receipts, transfers, sales…), target quantities, restock, counts and low-stock alerts come in later releases; this guide grows with them.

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
| `INVENTORY_MANAGE` | creating, editing and deleting categories, suppliers, items and locations |
| `INVENTORY_MOVEMENT_CREATE` | moving stock: operations, restock and counts (coming later) |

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

Hotels, hotel rooms and vacation rentals are created **by lymon-backend**, in step with LyHost (`PUT /v1/locations/by-ref/...`, section 6). The frontend creates the places LyHost doesn't know about, such as storerooms, laundries and bars.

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

## 6. For lymon-backend: service calls

lymon-backend calls the API on behalf of a user, with a shared key instead of a token. The frontend never uses this.

```http
X-Service-Key: <SERVICE_KEY of the inventory API>
X-Tenant-Id: <tenant uuid>
X-Actor-Id: <LyHost user uuid the call is made for>
X-Actor-Email: <that user's email>
```

It can call every endpoint, tenant-wide, and the audit log records the user named in the headers. Its main use now is keeping locations in step with LyHost:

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

## 7. Trying it locally

```bash
export DATABASE_URL=postgres://inventory:inventory@localhost:5434/inventory
docker compose up -d && cargo sqlx migrate run
LYHOST_JWT_SECRET=dev-secret SERVICE_KEY=dev-key cargo run
```

Then call it with a LyHost token signed with `dev-secret`, or with the service-key headers above (`X-Service-Key: dev-key` and any tenant and actor UUIDs). `GET /health` needs no auth.
