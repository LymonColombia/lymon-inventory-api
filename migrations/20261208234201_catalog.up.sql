CREATE TABLE categories (
    id          uuid        PRIMARY KEY,
    tenant_id   uuid        NOT NULL,
    name        text        NOT NULL CHECK (length(btrim(name)) BETWEEN 1 AND 100),
    description text        CHECK (length(description) <= 500),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    CONSTRAINT categories_tenant_id_id_key UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX categories_tenant_name_key
    ON categories (tenant_id, lower(name)) WHERE deleted_at IS NULL;

CREATE TABLE suppliers (
    id            uuid        PRIMARY KEY,
    tenant_id     uuid        NOT NULL,
    name          text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    contact_email text        NOT NULL CHECK (contact_email = lower(contact_email)),
    contact_phone text        NOT NULL CHECK (length(contact_phone) BETWEEN 1 AND 30),
    country       text        NOT NULL CHECK (length(country) BETWEEN 1 AND 80),
    city          text        NOT NULL CHECK (length(city) BETWEEN 1 AND 80),
    nit           text        NOT NULL CHECK (nit = upper(nit) AND length(nit) BETWEEN 1 AND 50),
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now(),
    deleted_at    timestamptz,
    CONSTRAINT suppliers_tenant_id_id_key UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX suppliers_tenant_nit_key
    ON suppliers (tenant_id, nit) WHERE deleted_at IS NULL;

CREATE TABLE items (
    id          uuid          PRIMARY KEY,
    tenant_id   uuid          NOT NULL,
    sku         text          NOT NULL CHECK (length(sku) BETWEEN 1 AND 64),
    barcode     text          CHECK (length(barcode) <= 64),
    name        text          NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    description text          CHECK (length(description) <= 2000),
    category_id uuid          NOT NULL,
    supplier_id uuid,
    kind        text          NOT NULL CHECK (kind IN ('CONSUMABLE', 'ASSET')),
    is_sellable boolean       NOT NULL DEFAULT false,
    sale_price  numeric(14,2) CHECK (sale_price >= 0),
    unit        text          NOT NULL CHECK (length(unit) BETWEEN 1 AND 30),
    min_stock   numeric(14,3) NOT NULL DEFAULT 0 CHECK (min_stock >= 0),
    image_key   text          CHECK (length(image_key) <= 500),
    is_active   boolean       NOT NULL DEFAULT true,
    created_at  timestamptz   NOT NULL DEFAULT now(),
    updated_at  timestamptz   NOT NULL DEFAULT now(),
    deleted_at  timestamptz,
    CONSTRAINT items_tenant_id_id_key UNIQUE (tenant_id, id),
    CONSTRAINT items_category_fk FOREIGN KEY (tenant_id, category_id)
        REFERENCES categories (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT items_supplier_fk FOREIGN KEY (tenant_id, supplier_id)
        REFERENCES suppliers (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT items_sellable_only_consumable CHECK (NOT is_sellable OR kind = 'CONSUMABLE'),
    CONSTRAINT items_sellable_needs_price CHECK (NOT is_sellable OR sale_price IS NOT NULL)
);
CREATE UNIQUE INDEX items_tenant_sku_key
    ON items (tenant_id, sku) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX items_tenant_barcode_key
    ON items (tenant_id, barcode) WHERE deleted_at IS NULL AND barcode IS NOT NULL;
CREATE INDEX items_category_idx ON items (tenant_id, category_id);
CREATE INDEX items_supplier_idx ON items (tenant_id, supplier_id) WHERE supplier_id IS NOT NULL;
