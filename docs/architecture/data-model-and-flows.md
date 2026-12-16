# Inventory API — data model and data flows

A general-purpose inventory service (Rust · Axum · SQLx · Postgres). Its first consumer is **LyHost**.
It serves every kind of LyHost customer, from a 200-room hotel with storerooms and a bar to one person renting one apartment.
JSON is camelCase. Tables are snake_case.

Contents:
1. [System context](#1-system-context)
2. [How LyHost places map to locations](#2-how-lyhost-places-map-to-locations)
3. [Data model (ER)](#3-data-model)
4. [Inside the API](#4-inside-the-api)
5. [Field mapping per write endpoint](#5-field-mapping)
6. [Stock flows](#6-stock-flows)
7. [Read flows](#7-read-flows)
8. [LyHost frontend: old calls → new calls](#8-lyhost-frontend-old-calls--new-calls)

---

## 1. System context

```mermaid
flowchart LR
    subgraph LYHOST["LyHost"]
        FE["lymon-frontend<br/>(Angular)<br/>admin, staff, housekeeping"]
        BE["lymon-backend<br/>(NestJS)<br/>hotels, rooms, rentals,<br/>reservations, folios"]
    end

    subgraph API["lymon-inventory-api (Rust · Axum)"]
        AUTH["Auth + scope<br/>LyHost JWT or service key"]
        ROUTES["/v1 routes"]
        DISP["Outbox dispatcher"]
    end

    DB[("Postgres<br/>inventory DB")]

    FE -- "Bearer LyHost JWT<br/>catalog, locations, operations,<br/>restock, counts, stock reads" --> AUTH
    BE -- "X-Service-Key + X-Tenant-Id<br/>location sync, guest charges" --> AUTH
    AUTH --> ROUTES
    ROUTES -- "SQLx, one tx per write" --> DB
    DB -- "outbox_events" --> DISP
    DISP -- "POST webhook, HMAC signed<br/>LOW_STOCK_CROSSED" --> BE
    BE -- "Brevo email" --> OWNER(["Tenant owner"])
```

| Caller | Authenticates with | Sends | Tenant and actor come from |
|---|---|---|---|
| LyHost frontend | `Authorization: Bearer <LyHost access JWT>` | Catalog and location CRUD, operations, restock, counts, stock reads | JWT `tenantId`, `userId`, `email` |
| LyHost backend | `X-Service-Key`, `X-Tenant-Id`, `X-Actor-Id`, `X-Actor-Email` | `PUT /v1/locations/by-ref/...` when hotels, rooms or rentals change; SALE operations when a guest is charged | The headers |

A client **never** sends `tenantId`, `actorId` or `actorEmail` in a JSON body.

---

## 2. How LyHost places map to locations

The inventory API keeps its own location tree. A LyHost hotel, room or rental is attached through an `externalRef` (`source / type / id`), never through a foreign key. If LyHost changes its model again, it changes which refs it sends; stock and history stay put.

```mermaid
flowchart TD
    subgraph T1["tenant: Hoteles Sol S.A.S. (hotel operator)"]
        HS["Hotel Sol<br/>SITE / HOTEL<br/>ref lyhost/hotel/h1"]
        HS --> BH["Bodega Hotel Sol<br/>STORAGE / STOREROOM"]
        HS --> LAV["Lavandería<br/>STORAGE / LAUNDRY"]
        HS --> BAR["Bar Terraza<br/>POINT_OF_SALE / BAR"]
        HS --> R201["Hab 201<br/>SPACE / ROOM<br/>ref lyhost/hotel_room/r201<br/>restock from: Bodega"]
        HS --> R202["Hab 202<br/>SPACE / ROOM<br/>ref lyhost/hotel_room/r202"]
    end

    subgraph T2["tenant: Ana Gómez (natural person host)"]
        GX["Edificio Mar<br/>SITE / BUILDING<br/>(grouping Ana created, no ref)"]
        GX --> A501["Room 501 in Hotel X<br/>SPACE / ROOM<br/>ref lyhost/vacation_rental/v1"]
        GX --> A502["Room 502 in Hotel X<br/>SPACE / ROOM<br/>ref lyhost/vacation_rental/v2"]
        GL["Glamping La Nube<br/>SPACE / GLAMPING<br/>ref lyhost/vacation_rental/v3"]
    end

    R201 -.- S201[/"stock in Hab 201:<br/>Toalla qty 2, target 2<br/>Agua 600ml qty 1, target 2<br/>Secador qty 1, target 1"/]
    GL -.- SGL[/"stock in Glamping:<br/>Leña qty 4, target 6<br/>no storeroom: receipts post here"/]
```

| LyHost entity | Location `kind` / `subtype` | Parent |
|---|---|---|
| Hotel | `SITE` / `HOTEL` | none |
| Hotel room | `SPACE` / `ROOM` | its hotel |
| Vacation rental (room in a hotel, house, apartment, glamping) | `SPACE` / `ROOM`, `HOUSE`, `APARTMENT`, `GLAMPING` | none, or a grouping SITE the host creates |
| Storeroom, laundry, kitchen | `STORAGE` / `STOREROOM`, `LAUNDRY`, `KITCHEN` | hotel or none |
| Bar, restaurant | `POINT_OF_SALE` / `BAR`, `RESTAURANT` | hotel |
| Today's units (room type × count), transitional | `SPACE` / `UNIT_TYPE` | hotel |

The tenant is the LyHost account that manages the inventory. Ana's rooms inside Hotel X belong to Ana's tenant, so the hotel operator never sees them.

---

## 3. Data model

```mermaid
erDiagram
    categories ||--o{ items : "classifies"
    suppliers |o--o{ items : "supplies"
    items ||--o{ stock_levels : "is stocked in"
    locations ||--o{ stock_levels : "holds"
    locations |o--o{ locations : "parent of"
    locations |o--o{ locations : "restocks from"
    stock_operations ||--|{ stock_movements : "has lines"
    items ||--o{ stock_movements : "moves"
    locations |o--o{ stock_movements : "from (source)"
    locations |o--o{ stock_movements : "to (destination)"
    stock_templates ||--|{ stock_template_items : "contains"
    items ||--o{ stock_template_items : "target qty of"
    locations ||--o{ stock_counts : "is counted"
    stock_counts ||--|{ stock_count_lines : "has lines"
    items ||--o{ stock_count_lines : "counted item"
    stock_counts |o--o| stock_operations : "posts as COUNT operation"

    categories {
        uuid id PK "uuid v7, made in Rust"
        uuid tenant_id "from token"
        text name "trimmed, unique per tenant on lower(name)"
        text description "nullable"
        timestamptz created_at
        timestamptz updated_at
        timestamptz deleted_at "soft delete"
    }

    suppliers {
        uuid id PK
        uuid tenant_id
        text name
        text contact_email "stored lowercased"
        text contact_phone
        text country
        text city
        text nit "UPPERCASED, unique per tenant"
        timestamptz created_at
        timestamptz updated_at
        timestamptz deleted_at
    }

    items {
        uuid id PK
        uuid tenant_id
        text sku "trimmed, unique per tenant"
        text barcode "nullable, unique per tenant"
        text name
        text description "nullable"
        uuid category_id FK
        uuid supplier_id FK "nullable"
        text kind "CONSUMABLE or ASSET"
        bool is_sellable "guest can be charged"
        numeric sale_price "nullable, 14_2"
        text unit "unidad, kg, litro, botella"
        numeric min_stock "threshold on tenant total"
        text image_key "nullable, product photo"
        bool is_active "deactivate keeps history"
        timestamptz created_at
        timestamptz updated_at
        timestamptz deleted_at
    }

    locations {
        uuid id PK
        uuid tenant_id
        uuid parent_id FK "nullable, tree"
        text kind "SITE, SPACE, STORAGE, POINT_OF_SALE"
        text subtype "HOTEL, ROOM, GLAMPING, STOREROOM, BAR"
        text name
        text code "nullable, e.g. 201"
        text external_source "nullable, lyhost"
        text external_type "nullable, hotel, hotel_room, vacation_rental"
        text external_id "nullable, id in LyHost"
        uuid restock_from_location_id FK "nullable"
        bool is_active
        timestamptz created_at
        timestamptz updated_at
        timestamptz deleted_at
    }

    stock_levels {
        uuid item_id PK, FK
        uuid location_id PK, FK
        uuid tenant_id
        numeric quantity "current stock here, never below 0"
        numeric min_stock "nullable, alert threshold here"
        numeric target_quantity "nullable, how much should be here"
        timestamptz updated_at
    }

    stock_operations {
        uuid id PK
        uuid tenant_id
        text type "RECEIPT ISSUE TRANSFER RESTOCK ADJUSTMENT SALE INTERNAL_USE COUNT"
        text status "POSTED"
        text reference_type "nullable, reservation, purchase, incident"
        text reference_id "nullable"
        text note "nullable"
        text idempotency_key "nullable, unique per tenant"
        uuid actor_id "from token or X-Actor-Id"
        text actor_email "stored lowercased"
        timestamptz created_at
    }

    stock_movements {
        uuid id PK
        uuid operation_id FK
        uuid tenant_id
        uuid item_id FK
        text type "IN OUT TRANSFER ADJUSTMENT SALE INTERNAL_USE"
        numeric quantity "always greater than 0"
        uuid from_location_id FK "nullable, stock leaves here"
        uuid to_location_id FK "nullable, stock arrives here"
        numeric unit_cost "nullable, on IN"
        numeric unit_price "nullable, snapshot on SALE"
        text reason "required on ADJUSTMENT"
        timestamptz created_at "append-only"
    }

    stock_templates {
        uuid id PK
        uuid tenant_id
        text name "e.g. Standard double room"
        text description
        timestamptz created_at
        timestamptz updated_at
    }

    stock_template_items {
        uuid tenant_id "part of both composite FKs"
        uuid template_id PK, FK
        uuid item_id PK, FK
        numeric target_quantity "greater than 0"
    }

    stock_counts {
        uuid id PK
        uuid tenant_id
        uuid location_id FK
        text status "OPEN, POSTED, CANCELLED, one OPEN per location"
        uuid operation_id FK "nullable, set on post if anything differed"
        uuid counted_by
        timestamptz created_at "snapshot time"
        timestamptz posted_at
    }

    stock_count_lines {
        uuid tenant_id "part of both composite FKs"
        uuid count_id PK, FK
        uuid item_id PK, FK
        numeric expected_qty "on hand when counted (when opened until then)"
        numeric counted_qty "nullable until counted"
    }

    audit_log {
        uuid id PK
        uuid tenant_id
        uuid actor_id
        text actor_email "stored lowercased"
        text action "ITEM_CREATED, SUPPLIER_DELETED"
        text entity_type "ITEM, CATEGORY, SUPPLIER, LOCATION, STOCK_TEMPLATE"
        uuid entity_id
        jsonb before_value "changed fields only"
        jsonb after_value
        text ip_address
        timestamptz created_at
    }

    outbox_events {
        uuid id PK
        uuid tenant_id
        text type "LOW_STOCK_CROSSED"
        jsonb payload
        int attempts
        text last_error
        timestamptz next_attempt_at "retry backoff, worker waits until then"
        timestamptz created_at
        timestamptz delivered_at "null until webhook 2xx"
        timestamptz failed_at "set when delivery is given up"
    }
```

Notes:
- `stock_levels.quantity` is the current balance. `stock_movements` is the history that explains it. The sum of a location's movements always equals its balance.
- `audit_log` and `outbox_events` have no foreign keys on purpose: they must outlive the rows they describe.
- Money is `numeric(14,2)` and quantities are `numeric(14,3)`. Mermaid can't show precision, so the ER says `14_2`.
- **Every foreign key includes `tenant_id`.** Each parent table has `UNIQUE (tenant_id, id)` and children reference `(tenant_id, x_id)`, so Postgres rejects a row that points to another tenant's data. The line tables carry `tenant_id` for this reason.
- **Deletes:** `RESTRICT` everywhere (rows are soft-deleted), except line tables, which `CASCADE` from their header (`stock_template_items`, `stock_count_lines`).
- **The ledger is append-only.** A trigger rejects `UPDATE` and `DELETE` on `stock_operations` and `stock_movements`; mistakes are fixed with a new operation.
- **Checks in the database:** `stock_levels.quantity >= 0`, movement `quantity > 0`, which of from/to each movement type needs, `reason` on ADJUSTMENT, `unit_price` only on SALE, ASSET items can't be sellable, and sellable items need a `sale_price`.
- Emails are plain `text` stored lowercased (not `citext`), because SQLx maps `text` to `String` directly.

---

## 4. Inside the API

One Rust crate (`lymon-inventory-api`) built on Axum + SQLx, organized **by feature**. Every feature folder is split into layer folders, with a `mod.rs` and one file per entity in each:

| Folder | Holds | Never imports |
|---|---|---|
| `models/` | Structs, enums and business rules as pure functions. `*_dto.rs` files hold the camelCase request/response shapes (`serde`) and their conversions | `sqlx`, `axum` |
| `repos/` | SQL (`sqlx::query!`, checked against the schema at compile time) and row ↔ model mapping | `axum` |
| `services/` | Use cases and transactions; every write goes through here | `axum` |
| `routes/` | Axum handlers; they read and return the DTOs from `models/` | raw SQL |

```
src/catalog/
├── mod.rs
├── models/    mod.rs · category.rs · supplier.rs · item.rs
│              category_dto.rs · supplier_dto.rs · item_dto.rs
├── repos/     mod.rs · category.rs · supplier.rs · item.rs
├── services/  mod.rs · category.rs · supplier.rs · item.rs
└── routes/    mod.rs · category.rs · supplier.rs · item.rs
```

### 4.1 Modules and the tables they own

```mermaid
flowchart LR
    MAIN["main.rs · app.rs · config.rs<br/>pool, migrations, router,<br/>dispatcher task, shutdown"]
    SHARED["shared/<br/>auth · scope · error · response<br/>pagination · ids · audit"]

    CAT["catalog/<br/>models · repos · services · routes"]
    LOC["locations/<br/>models · repos · services · routes"]
    STK["stock/<br/>models · repos · services · routes"]
    CNT["counts/<br/>models · repos · services · routes"]
    OBX["outbox/<br/>models · repos · services"]

    T1[("categories<br/>suppliers<br/>items")]
    T2[("locations<br/>stock_templates<br/>stock_template_items")]
    T3[("stock_levels<br/>stock_operations<br/>stock_movements")]
    T4[("stock_counts<br/>stock_count_lines")]
    T5[("outbox_events")]
    T6[("audit_log")]

    MAIN --> CAT & LOC & STK & CNT & OBX
    CAT --> T1
    LOC --> T2
    STK --> T3
    CNT --> T4
    OBX --> T5
    SHARED --> T6

    STK -. "reads items" .-> CAT
    STK -. "reads locations, templates" .-> LOC
    CNT -. "posts COUNT operation" .-> STK
    STK -. "writes event in same tx" .-> OBX
```

- **Each table has one owning module**, and only that module's `repos/` write to it.
- **Other modules call the owner's functions** instead of querying its table. For example, `stock/` asks `catalog/` for the items of an operation.
- **One exception, inside a transaction:** a function that writes to the owner's tables can receive the open transaction (`&mut PgConnection`). `counts/` uses this when it posts its COUNT operation through `stock::repos`, so both happen in one transaction.

### 4.2 Path of one request: `POST /v1/operations`

```mermaid
flowchart LR
    REQ["HTTP request<br/>JSON camelCase"] --> MW["tower-http<br/>request-id, trace, CORS"]
    MW --> EXT

    subgraph SH["shared/"]
        EXT["auth.rs: Principal<br/>(LyHost JWT or service key)"]
        SC["scope.rs<br/>allowed location subtrees"]
        ENV["response.rs: {message, data}<br/>error.rs: {statusCode, code,<br/>message, details}"]
    end

    subgraph ST["stock/"]
        R["routes/operation.rs<br/>post_operation handler<br/>ValidJson of PostOperationRequest<br/>Idempotency-Key header<br/>checks INVENTORY_MOVEMENT_CREATE"]
        SV["services/operation.rs<br/>post_operation()"]
        M["models/operation.rs<br/>Operation::validate()<br/>direction per type,<br/>sellable and kind rules"]
        RP["repos/operation.rs<br/>post_operation(tx)<br/>conditional UPDATE,<br/>ON CONFLICT upsert,<br/>INSERT movements"]
    end

    subgraph CT["catalog/ and locations/"]
        LD["repos/<br/>load items and<br/>locations of the lines"]
    end

    subgraph OB["outbox/"]
        OE["repos/event.rs<br/>insert LOW_STOCK_CROSSED"]
    end

    DB[("Postgres<br/>one transaction")]

    EXT --> R --> SV
    SV --> SC
    SV --> LD
    SV --> M
    SV --> RP
    RP --> DB
    RP --> OE --> DB
    SV --> R --> ENV --> RES["HTTP response"]
```

**Simple CRUD uses the same layers.** `POST /v1/categories` goes `routes/category.rs` → `services/category.rs` → `models/category.rs` (`Category::create`) → `repos/category.rs` (`insert_category`, plus the audit row in the same transaction) and back. Reads can go from route to repo directly.

### 4.3 Where things are checked

| Check | Where | Example |
|---|---|---|
| Token, permission, tenant | `shared/auth.rs` | 401 on a refresh token, 403 without `INVENTORY_MANAGE` |
| Request shape | `models/*_dto.rs` (`serde`) | `quantity` missing, bad UUID, unknown `kind` |
| Scope | `shared/scope.rs`, called by the service or handler | staff of Hotel Sol posting to a room of another hotel → 404 |
| Business rules | `models/`, pure functions | SALE of a non-sellable item → 400 |
| Last line of defense | Postgres constraints | composite tenant FKs, `quantity >= 0`, movement direction CHECK, unique SKU |
| SQL correctness | `cargo build` (`sqlx::query!` against the schema) | misspelled column fails the build |

### 4.4 Error responses

All errors leave through `shared/error.rs` with the same shape.

| Source of the error | HTTP | `code` |
|---|---|---|
| Missing or bad token, guest token, refresh token | 401 | `UNAUTHORIZED` |
| Missing permission | 403 | `FORBIDDEN` |
| Bad JSON, bad UUID in path, failed validation | 400 | `VALIDATION_ERROR` |
| Domain rule (e.g. SALE of a non-sellable item) | 400 | `DOMAIN_RULE_VIOLATION` |
| Row missing, in another tenant, or outside the user's scope | 404 | `ITEM_NOT_FOUND`, `LOCATION_NOT_FOUND`… |
| Duplicate SKU, barcode, NIT, name or external ref | 409 | `ITEM_SKU_TAKEN`… |
| Not enough stock on a line | 409 | `INSUFFICIENT_STOCK` (with `details.line`) |
| Anything else | 500 | `INTERNAL_ERROR` |

---

## 5. Field mapping

In every diagram below:
- **JSON** = request body.
- **Auth** = values from the JWT or service headers, never from the body.
- **Server** = values the API generates.
- Arrow labels say what happens to the value on the way.

### 5.1 `POST /v1/categories` → `categories`

```mermaid
flowchart LR
    subgraph JSON["JSON body"]
        j1["name"]
        j2["description?"]
    end
    subgraph AUTH["Auth"]
        a1["tenantId"]
    end
    subgraph SRV["Server"]
        s1["Uuid::now_v7()"]
        s2["now()"]
    end
    subgraph TBL["categories"]
        c_id["id"]
        c_t["tenant_id"]
        c_n["name"]
        c_d["description"]
        c_ts["created_at, updated_at"]
    end
    j1 -->|"trim, 1 to 100 chars,<br/>unique lower(name)"| c_n
    j2 -->|"trim, max 500, empty to NULL"| c_d
    a1 --> c_t
    s1 --> c_id
    s2 --> c_ts
```

### 5.2 `POST /v1/suppliers` → `suppliers`

```mermaid
flowchart LR
    subgraph JSON["JSON body"]
        j1["name"]
        j2["contactEmail"]
        j3["contactPhone"]
        j4["country"]
        j5["city"]
        j6["nit"]
    end
    subgraph AUTH["Auth"]
        a1["tenantId"]
    end
    subgraph SRV["Server"]
        s1["Uuid::now_v7()"]
        s2["now()"]
    end
    subgraph TBL["suppliers"]
        c_id["id"]
        c_t["tenant_id"]
        c_n["name"]
        c_e["contact_email"]
        c_p["contact_phone"]
        c_co["country"]
        c_ci["city"]
        c_nit["nit"]
        c_ts["created_at, updated_at"]
    end
    j1 -->|"trim, max 120"| c_n
    j2 -->|"trim, lowercase,<br/>email format"| c_e
    j3 -->|"trim, max 30"| c_p
    j4 -->|"trim, max 80"| c_co
    j5 -->|"trim, max 80"| c_ci
    j6 -->|"trim, UPPERCASE,<br/>unique per tenant"| c_nit
    a1 --> c_t
    s1 --> c_id
    s2 --> c_ts
    AUD["audit_log<br/>SUPPLIER_CREATED"]
    TBL -. "same tx" .-> AUD
```

### 5.3 `POST /v1/items` → `items`

```mermaid
flowchart LR
    subgraph JSON["JSON body"]
        j1["sku"]
        j2["barcode?"]
        j3["name"]
        j4["description?"]
        j5["categoryId"]
        j6["supplierId?"]
        j7["kind"]
        j8["isSellable?"]
        j9["salePrice?"]
        j10["unit"]
        j11["minStock"]
        j12["imageKey?"]
    end
    subgraph AUTH["Auth"]
        a1["tenantId"]
    end
    subgraph SRV["Server"]
        s1["Uuid::now_v7()"]
        s2["now()"]
    end
    subgraph TBL["items"]
        c_id["id"]
        c_t["tenant_id"]
        c_sku["sku"]
        c_bc["barcode"]
        c_n["name"]
        c_d["description"]
        c_cat["category_id"]
        c_sup["supplier_id"]
        c_k["kind"]
        c_s["is_sellable"]
        c_sp["sale_price"]
        c_u["unit"]
        c_min["min_stock"]
        c_img["image_key"]
        c_a["is_active = true"]
        c_ts["created_at, updated_at"]
    end
    j1 -->|"trim, required,<br/>unique per tenant"| c_sku
    j2 -->|"trim, unique per tenant if set"| c_bc
    j3 -->|"trim, required"| c_n
    j4 -->|"trim, empty to NULL"| c_d
    j5 -->|"same tenant, else 404"| c_cat
    j6 -->|"same tenant, else 404"| c_sup
    j7 -->|"CONSUMABLE or ASSET"| c_k
    j8 -->|"default false,<br/>ASSET must be false"| c_s
    j9 -->|"decimal, 0 or more,<br/>required if sellable"| c_sp
    j10 -->|"trim, required"| c_u
    j11 -->|"decimal, 0 or more"| c_min
    j12 --> c_img
    a1 --> c_t
    s1 --> c_id
    s2 --> c_ts
```

An item has no stock field. Stock arrives through a RECEIPT operation into a location, so the first units also show up in the history.

### 5.4 `PUT /v1/locations/by-ref/{source}/{type}/{externalId}` → `locations`

The same body is used by `POST /v1/locations` without the path part and with an optional `parentId`.

```mermaid
flowchart LR
    subgraph PATH["Path"]
        p1["source = lyhost"]
        p2["type = hotel_room"]
        p3["externalId"]
    end
    subgraph JSON["JSON body"]
        j1["name"]
        j2["kind"]
        j3["subtype?"]
        j4["code?"]
        j5["parentRef?<br/>{source, type, id}"]
        j6["restockFromLocationId?"]
    end
    subgraph AUTH["Auth (service key)"]
        a1["X-Tenant-Id"]
    end
    subgraph TBL["locations"]
        c_id["id"]
        c_t["tenant_id"]
        c_n["name"]
        c_k["kind"]
        c_st["subtype"]
        c_c["code"]
        c_par["parent_id"]
        c_rf["restock_from_location_id"]
        c_es["external_source"]
        c_et["external_type"]
        c_ei["external_id"]
    end
    j1 -->|"trim, required"| c_n
    j2 -->|"SITE, SPACE, STORAGE<br/>or POINT_OF_SALE"| c_k
    j3 -->|"trim, UPPERCASE"| c_st
    j4 --> c_c
    j5 -->|"looked up by ref,<br/>same tenant, no cycle"| c_par
    j6 -->|"same tenant"| c_rf
    p1 --> c_es
    p2 --> c_et
    p3 --> c_ei
    a1 --> c_t
    UPS{"row with this ref exists?"}
    PATH --> UPS
    UPS -->|"yes: UPDATE name, subtype,<br/>code, parent"| TBL
    UPS -->|"no: INSERT, new uuid v7"| TBL
```

### 5.5 Target quantities → `stock_levels`

`PUT /v1/locations/{id}/targets` sets them for one location. `POST /v1/stock-templates/{id}/apply` copies a template to many.

```mermaid
flowchart LR
    subgraph JSON1["PUT targets body"]
        j1["lines[].itemId"]
        j2["lines[].targetQuantity"]
        j3["lines[].minStock?"]
    end
    subgraph JSON2["POST apply body"]
        k1["locationIds[]"]
    end
    subgraph TPL["stock_template_items"]
        t1["item_id"]
        t2["target_quantity"]
    end
    subgraph PATH["Path"]
        p1["location id"]
        p2["template id"]
    end
    subgraph TBL["stock_levels (upsert)"]
        c_i["item_id"]
        c_l["location_id"]
        c_q["quantity: untouched,<br/>0 if row is new"]
        c_p["target_quantity"]
        c_m["min_stock"]
    end
    p1 --> c_l
    j1 --> c_i
    j2 -->|"0 or more"| c_p
    j3 --> c_m
    p2 --> TPL
    t1 -->|"for each location in locationIds"| c_i
    t2 --> c_p
    k1 --> c_l
```

Target quantities never change `quantity`. Only operations do.

### 5.6 `POST /v1/operations` → `stock_operations` + `stock_movements` + `stock_levels`

```mermaid
flowchart LR
    subgraph JSON["JSON body"]
        d1["type"]
        d2["referenceType?"]
        d3["referenceId?"]
        d4["note?"]
        subgraph LINES["lines[] (1 to 200)"]
            l1["itemId"]
            l2["quantity"]
            l3["fromLocationId?"]
            l4["toLocationId?"]
            l5["unitCost?"]
            l6["reason?"]
        end
    end
    subgraph HDR["Headers"]
        h1["Idempotency-Key?"]
    end
    subgraph AUTH["Auth"]
        a1["tenantId"]
        a2["userId or X-Actor-Id"]
        a3["email or X-Actor-Email"]
    end
    subgraph DOC["stock_operations (1 row)"]
        x_id["id"]
        x_t["tenant_id"]
        x_ty["type"]
        x_rt["reference_type"]
        x_ri["reference_id"]
        x_n["note"]
        x_k["idempotency_key"]
        x_ai["actor_id"]
        x_ae["actor_email"]
    end
    subgraph MOV["stock_movements (1 row per line)"]
        m_doc["operation_id"]
        m_i["item_id"]
        m_ty["type"]
        m_q["quantity"]
        m_f["from_location_id"]
        m_to["to_location_id"]
        m_c["unit_cost"]
        m_p["unit_price"]
        m_r["reason"]
    end
    subgraph LVL["stock_levels"]
        v_from["(item, from):<br/>quantity minus q"]
        v_to["(item, to):<br/>quantity plus q"]
    end
    ITEM["items.sale_price"]

    d1 --> x_ty
    d1 -->|"line type derived,<br/>see 6.1"| m_ty
    d2 --> x_rt
    d3 --> x_ri
    d4 --> x_n
    h1 -->|"unique per tenant"| x_k
    a1 --> x_t
    a2 --> x_ai
    a3 --> x_ae
    x_id --> m_doc
    l1 --> m_i
    l2 -->|"decimal greater than 0"| m_q
    l3 -->|"in user's scope"| m_f
    l4 -->|"in user's scope"| m_to
    l5 --> m_c
    l6 -->|"required on ADJUSTMENT"| m_r
    ITEM -->|"snapshot on SALE"| m_p
    l3 --> v_from
    l4 --> v_to
```

---

## 6. Stock flows

### 6.1 Operation types and the lines they create

```mermaid
flowchart LR
    RCPT["RECEIPT<br/>purchase arrives"] -->|"IN lines: to only"| A1(("to"))
    ISS["ISSUE<br/>generic exit, discard"] -->|"OUT lines: from only"| A2(("from"))
    TRF["TRANSFER<br/>move between places"] -->|"TRANSFER lines: from and to"| A3(("from")) --> A4(("to"))
    RST["RESTOCK<br/>fill a room to its targets<br/>(built by the API)"] -->|"TRANSFER lines"| A5(("storeroom")) --> A6(("room"))
    ADJ["ADJUSTMENT<br/>loss, damage, correction<br/>reason required"] -->|"ADJUSTMENT lines:<br/>to = increase, from = decrease"| A7(("one side"))
    SALE["SALE<br/>guest charged<br/>CONSUMABLE + sellable"] -->|"SALE lines: from only,<br/>unit_price snapshot"| A8(("from"))
    USE["INTERNAL_USE<br/>amenities, cleaning<br/>CONSUMABLE only"] -->|"INTERNAL_USE lines: from only"| A9(("from"))
    CNT["COUNT<br/>(built when a count is posted)"] -->|"ADJUSTMENT lines,<br/>reason count"| A10(("counted place"))
```

ASSET items (TV, hairdryer, towels as linen) only appear in RECEIPT, ISSUE, TRANSFER, RESTOCK, ADJUSTMENT and COUNT.

### 6.2 Posting an operation (the core transaction)

Example: the storeroom sends 20 towels and 10 waters to Hab 201.

```mermaid
sequenceDiagram
    autonumber
    participant FE as LyHost frontend
    participant API as Rust API
    participant DB as Postgres

    FE->>API: POST /v1/operations<br/>Bearer JWT, Idempotency-Key: k1<br/>{type: TRANSFER, lines: [<br/>{itemId: toalla, quantity: 20, from: bodega, to: hab201},<br/>{itemId: agua, quantity: 10, from: bodega, to: hab201}]}
    API->>API: verify JWT, tenantId, userId, email<br/>check INVENTORY_MOVEMENT_CREATE<br/>bodega and hab201 inside the user's scope
    API->>DB: BEGIN
    API->>DB: SELECT id FROM stock_operations<br/>WHERE tenant_id = t AND idempotency_key = 'k1'
    DB-->>API: none, first time
    API->>DB: load items and locations of all lines (same tenant, active)
    Note over API: line rules pass
    loop each line, sorted by (item_id, location_id)
        API->>DB: UPDATE stock_levels SET quantity = quantity - q<br/>WHERE item_id = i AND location_id = bodega AND quantity >= q<br/>RETURNING quantity
        DB-->>API: new balance, or no row
        API->>DB: INSERT INTO stock_levels (i, hab201, q)<br/>ON CONFLICT DO UPDATE SET quantity = quantity + q
    end
    API->>DB: INSERT stock_operations (1 row)
    API->>DB: INSERT stock_movements (2 rows)
    API->>DB: low-stock check on touched rows and item totals,<br/>INSERT outbox_events if a threshold was crossed
    API->>DB: COMMIT
    API-->>FE: 201 {message, data: {operationId, type,<br/>balances: [{itemId, locationId, quantity}, …]}}
```

- If a decrement returns no row, the whole operation rolls back and the API answers 409 `INSUFFICIENT_STOCK` with the failing line. An operation either applies fully or not at all.
- Two operations at the same time can't both pass the `quantity >= q` check, because Postgres locks the row during the update.
- The same `Idempotency-Key` again returns the first operation without moving stock.

### 6.3 Housekeeping restock after checkout

```mermaid
sequenceDiagram
    autonumber
    actor HK as Housekeeper
    participant FE as LyHost frontend
    participant API as Rust API
    participant DB as Postgres

    HK->>FE: open Hab 201
    FE->>API: GET /v1/locations/{hab201}/restock-preview
    API->>DB: stock_levels of hab201 where target_quantity > quantity
    API->>DB: source = hab201.restock_from_location_id,<br/>else the parent's
    API->>DB: available quantity of each item in the source
    API-->>FE: [{item: Toalla, shortage: 2, available: 40, willMove: 2},<br/>{item: Agua, shortage: 1, available: 0, willMove: 0}]
    HK->>FE: confirm
    FE->>API: POST /v1/locations/{hab201}/restock<br/>Idempotency-Key: restock-201-2026-12-06
    API->>DB: same transaction as 6.2, operation type RESTOCK,<br/>only the lines that can move
    API-->>FE: 201 {operationId, moved: [...], missing: [{item: Agua, qty: 1}]}
```

### 6.4 Physical count of a room or storeroom

```mermaid
sequenceDiagram
    autonumber
    participant FE as LyHost frontend
    participant API as Rust API
    participant DB as Postgres

    FE->>API: POST /v1/counts {locationId: hab201}
    API->>DB: INSERT stock_counts (OPEN)<br/>INSERT stock_count_lines with expected_qty = current quantity
    API-->>FE: {countId, lines: [{item, expectedQty}]}
    FE->>API: PUT /v1/counts/{id}/lines<br/>[{itemId: toalla, countedQty: 1}, {itemId: secador, countedQty: 1}]
    API->>DB: SELECT quantity FROM stock_levels (current on hand)<br/>UPDATE stock_count_lines SET counted_qty, expected_qty = current quantity
    FE->>API: POST /v1/counts/{id}/post
    API->>DB: BEGIN
    API->>DB: difference per line = counted_qty - expected_qty (on hand when counted)
    API->>DB: post COUNT operation with ADJUSTMENT lines<br/>(toalla: from hab201, qty 1, reason count)
    API->>DB: UPDATE stock_counts SET status = POSTED, operation_id, posted_at
    API->>DB: COMMIT
    API-->>FE: {operationId, adjustments: [{item: Toalla, delta: -1}]}
```

`expected_qty` is taken again when each line is counted, so the difference is measured against the stock at that moment, then applied as a delta when posting:

- A movement **before** an item is counted is already in what was counted. Example: 5 towels when the count opens, 3 sold, 2 counted. On hand at counting is 2, so the difference is 0 and the sale is not taken off twice.
- A movement **after** an item is counted is kept. Example: 5 on hand, 4 counted (difference −1), then 1 sold (on hand 4). Posting takes 1 off: 3, which is what is on the shelf.

The snapshot from opening is only a hint shown to the person counting.

**Accepted limitation.** The baseline is the stock on record when the API saves the line, read from `stock_levels` in the same transaction, not the moment the item was physically counted. Stock that moves between counting an item and saving it skews that line by that amount. So does a retry of `PUT /lines` after such a movement. This is deliberate: those windows are seconds long, and closing them exactly needs either client clocks the server can't trust or locking the location against sales while a count is open. The safeguards are:

- the count screen saves each item as it is counted, so the window stays short;
- the count's `difference` per line is shown before posting, so a person confirms it;
- an odd result is corrected with a recount of that item, or an `ADJUSTMENT`.

### 6.5 Guest charge from the LyHost backend (Phase 2 flow, same endpoint)

```mermaid
sequenceDiagram
    autonumber
    participant BE as LyHost backend
    participant API as Rust API
    participant DB as Postgres
    participant DSP as Outbox dispatcher

    BE->>API: POST /v1/operations<br/>X-Service-Key, X-Tenant-Id, X-Actor-Id, X-Actor-Email<br/>Idempotency-Key: res-881-minibar-3<br/>{type: SALE, referenceType: reservation, referenceId: 881,<br/>lines: [{itemId: agua, quantity: 1, fromLocationId: hab201}]}
    API->>DB: transaction as in 6.2
    Note over API: agua is CONSUMABLE and sellable,<br/>unit_price = items.sale_price
    API->>DB: agua total now 4, items.min_stock 5, crossed:<br/>INSERT outbox_events LOW_STOCK_CROSSED
    API-->>BE: 201 {operationId, lines: [{itemId, quantity, unitPrice}]}
    Note over BE: LyHost adds the charge to the guest folio

    loop every few seconds
        DSP->>DB: SELECT … FROM outbox_events<br/>WHERE delivered_at IS NULL AND failed_at IS NULL<br/>AND next_attempt_at <= now()<br/>FOR UPDATE SKIP LOCKED LIMIT 50
        DSP->>BE: POST LYHOST_WEBHOOK_URL<br/>X-Signature: HMAC-SHA256(payload)
        BE-->>DSP: 2xx
        DSP->>DB: UPDATE outbox_events SET delivered_at = now()
    end
    Note over BE: LyHost emails the tenant owner (Brevo)
```

Delivery is retried with a backoff of 2, 4, 8… seconds, capped at one hour, and given up after 20 attempts (about 9 hours): the dispatcher sets `failed_at` and stops picking the event up. A 4xx answer other than 408 or 429 means LyHost will never accept the event, so it is given up at once. Events with `failed_at` set are kept for inspection and can be re-queued by clearing `failed_at` and resetting `attempts`.

### 6.6 LyHost keeps the location tree in step

```mermaid
sequenceDiagram
    autonumber
    actor U as Hotel admin
    participant BE as LyHost backend
    participant API as Rust API
    participant DB as Postgres

    U->>BE: create room "Hab 203" in Hotel Sol
    BE->>BE: save room in LyHost DB
    BE->>API: PUT /v1/locations/by-ref/lyhost/hotel_room/{roomId}<br/>X-Service-Key, X-Tenant-Id<br/>{name: "Hab 203", kind: SPACE, subtype: ROOM, code: "203",<br/>parentRef: {source: lyhost, type: hotel, id: hotelId}}
    API->>DB: resolve parentRef to the Hotel Sol location
    API->>DB: INSERT … ON CONFLICT (tenant_id, external_source,<br/>external_type, external_id) DO UPDATE
    API-->>BE: 200 {data: {locationId}}
    Note over BE,API: renamed: same PUT, row updated<br/>deleted: DELETE /v1/locations/{id},<br/>409 while it still holds stock
```

### 6.7 Who can see what (scope)

```mermaid
flowchart LR
    JWT["LyHost JWT<br/>roleAssignments[].scope"] --> Q{"owner or<br/>TENANT scope?"}
    Q -->|"yes"| ALL["every location of the tenant"]
    Q -->|"no: PROPERTY or UNIT<br/>resourceIds"| RES["locations whose external_id<br/>is in resourceIds"]
    RES --> SUB["plus all their descendants<br/>(recursive query)"]
    SUB --> F["filter on every location-bound<br/>read and write, else 404"]
    ALL --> F
```

Catalog endpoints (items, categories, suppliers) stay tenant-wide. Stock, operations, restock and counts are filtered by scope.

---

## 7. Read flows

### 7.1 "What is in Hab 201?" and "What is in all of Hotel Sol?"

```mermaid
sequenceDiagram
    participant FE as LyHost frontend
    participant API as Rust API
    participant DB as Postgres

    FE->>API: GET /v1/locations/{hab201}/stock
    API->>DB: SELECT i.id, i.sku, i.name, i.unit, i.kind,<br/>s.quantity, s.target_quantity, s.min_stock<br/>FROM stock_levels s JOIN items i ON i.id = s.item_id<br/>WHERE s.tenant_id = t AND s.location_id = hab201
    API-->>FE: {data: {items: [{item: {id, sku, name, unit, kind},<br/>quantity, targetQuantity, shortage, lowStock}], pagination}}

    FE->>API: GET /v1/locations/{hotelSol}/stock?includeDescendants=true
    API->>DB: WITH RECURSIVE tree AS (hotelSol and descendants)<br/>SELECT item, SUM(quantity), SUM(target_quantity)<br/>FROM stock_levels WHERE location_id IN tree GROUP BY item
    API-->>FE: totals per item across the hotel, its rooms, storeroom and bar
```

`shortage` = max(targetQuantity − quantity, 0). `lowStock` = quantity ≤ minStock, when minStock is set.

### 7.2 Item fields in responses

```mermaid
flowchart LR
    subgraph TBL["items and joins"]
        c1["id"]
        c2["sku, barcode"]
        c3["name, description"]
        c4["category_id and categories.name"]
        c5["supplier_id and suppliers.name"]
        c6["kind"]
        c7["is_sellable, sale_price"]
        c8["unit"]
        c9["min_stock"]
        c10["SUM(stock_levels.quantity)"]
        c11["image_key"]
        c12["is_active"]
        c13["created_at, updated_at"]
    end
    subgraph JSON["JSON response"]
        r1["id"]
        r2["sku, barcode"]
        r3["name, description"]
        r4["category: {id, name}"]
        r5["supplier: {id, name} or null"]
        r6["kind"]
        r7["isSellable, salePrice"]
        r8["unit"]
        r9["minStock"]
        r10["totalStock"]
        r11["lowStock"]
        r12["imageUrl"]
        r13["isActive"]
        r14["createdAt, updatedAt (ISO 8601)"]
    end
    c1 --> r1
    c2 --> r2
    c3 --> r3
    c4 --> r4
    c5 --> r5
    c6 --> r6
    c7 --> r7
    c8 --> r8
    c9 --> r9
    c10 --> r10
    c9 -->|"totalStock at or below minStock,<br/>when minStock is above 0"| r11
    c10 --> r11
    c11 -->|"signed URL"| r12
    c12 --> r13
    c13 --> r14
```

The nested `category` and `supplier` objects resolve `backend-pending.md` §1.4 and §6.3. The frontend no longer makes one request per supplier to show names.

### 7.3 Two low-stock thresholds

There are two thresholds because they answer two different questions. They are not two versions of the same number, so they can disagree and both be right: the tenant can have plenty of towels overall while one storeroom runs out.

| Threshold | Compared with | Question it answers | Shown as | Set with |
| --- | --- | --- | --- | --- |
| `items.min_stock` | the item's total across every location of the tenant | Do we need to buy more from the supplier? | `lowStock` on items, `GET /v1/items?lowStock=true` | `POST/PATCH /v1/items` |
| `stock_levels.min_stock` | the quantity in one location | Does this place need refilling from a storeroom? | `lowStock` on stock levels, `GET /v1/alerts/low-stock` | `PUT /v1/locations/{id}/targets` |

Both drive the `LOW_STOCK_CROSSED` event, and only when a quantity goes from above the threshold to at or below it. The payload says which threshold was crossed:

- `{"threshold": "ITEM_TOTAL", "itemId", "quantity", "minStock"}`
- `{"threshold": "LOCATION", "itemId", "locationId", "quantity", "minStock"}`

An operation that crosses both sends two events.

---

## 8. LyHost frontend: old calls → new calls

| Today (lymon-backend) | New (inventory API) |
|---|---|
| `POST /properties/{propertyId}/inventory/items` with `initialStock` | `POST /v1/items`, then `POST /v1/operations` type `RECEIPT` into a location |
| `GET /properties/{propertyId}/inventory/items` | `GET /v1/locations/{hotelLocationId}/stock?includeDescendants=true`, or `GET /v1/items` for the catalog |
| `PATCH /properties/{propertyId}/inventory/items/{itemId}` with `currentStock` | `PATCH /v1/items/{itemId}` (no stock field), plus an `ADJUSTMENT` operation or a count |
| `DELETE /properties/{propertyId}/inventory/items/{itemId}` | `DELETE /v1/items/{itemId}` (409 while stock > 0) or `PATCH {isActive: false}` |
| `PATCH /properties/{propertyId}/inventory/items/{itemId}/supplier` | `PATCH /v1/items/{itemId}` with `supplierId` |
| `POST /properties/{propertyId}/inventory/movements` | `POST /v1/operations` |
| `GET /properties/{propertyId}/inventory/alerts/low-stock` | `GET /v1/alerts/low-stock?locationId=` |
| `GET`, `POST /inventory/categories` | `GET`, `POST /v1/categories` |
| `/suppliers/...` | `/v1/suppliers/...` |
| (none) | `restock-preview`, `restock`, `counts`, `targets`, `stock-templates` |
