CREATE TABLE stock_levels (
    tenant_id   uuid          NOT NULL,
    item_id     uuid          NOT NULL,
    location_id uuid          NOT NULL,
    quantity    numeric(14,3) NOT NULL DEFAULT 0 CHECK (quantity >= 0),
    min_stock   numeric(14,3) CHECK (min_stock >= 0),
    target_quantity   numeric(14,3) CHECK (target_quantity >= 0),
    updated_at  timestamptz   NOT NULL DEFAULT now(),
    CONSTRAINT stock_levels_pkey PRIMARY KEY (item_id, location_id),
    CONSTRAINT stock_levels_item_fk FOREIGN KEY (tenant_id, item_id)
        REFERENCES items (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT stock_levels_location_fk FOREIGN KEY (tenant_id, location_id)
        REFERENCES locations (tenant_id, id) ON DELETE RESTRICT
);
CREATE INDEX stock_levels_location_idx ON stock_levels (tenant_id, location_id);
CREATE INDEX stock_levels_low_idx ON stock_levels (tenant_id)
    WHERE min_stock IS NOT NULL AND quantity <= min_stock;

CREATE TABLE stock_operations (
    id              uuid        PRIMARY KEY,
    tenant_id       uuid        NOT NULL,
    type            text        NOT NULL CHECK (type IN ('RECEIPT', 'ISSUE', 'TRANSFER', 'RESTOCK',
                                                         'ADJUSTMENT', 'SALE', 'INTERNAL_USE', 'COUNT')),
    status          text        NOT NULL DEFAULT 'POSTED' CHECK (status IN ('POSTED')),
    reference_type  text        CHECK (length(reference_type) <= 50),
    reference_id    text        CHECK (length(reference_id) <= 100),
    note            text        CHECK (length(note) <= 1000),
    idempotency_key text        CHECK (length(idempotency_key) <= 200),
    actor_id        uuid        NOT NULL,
    actor_email     text        NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT stock_operations_tenant_id_id_key UNIQUE (tenant_id, id),
    CONSTRAINT stock_operations_reference_complete
        CHECK (num_nulls(reference_type, reference_id) IN (0, 2))
);
CREATE UNIQUE INDEX stock_operations_idempotency_key
    ON stock_operations (tenant_id, idempotency_key) WHERE idempotency_key IS NOT NULL;
CREATE INDEX stock_operations_created_idx ON stock_operations (tenant_id, created_at DESC);
CREATE INDEX stock_operations_reference_idx
    ON stock_operations (tenant_id, reference_type, reference_id) WHERE reference_id IS NOT NULL;

CREATE TABLE stock_movements (
    id               uuid          PRIMARY KEY,
    operation_id     uuid          NOT NULL,
    tenant_id        uuid          NOT NULL,
    item_id          uuid          NOT NULL,
    type             text          NOT NULL
        CHECK (type IN ('IN', 'OUT', 'TRANSFER', 'ADJUSTMENT', 'SALE', 'INTERNAL_USE')),
    quantity         numeric(14,3) NOT NULL CHECK (quantity > 0),
    from_location_id uuid,
    to_location_id   uuid,
    unit_cost        numeric(14,2) CHECK (unit_cost >= 0),
    unit_price       numeric(14,2) CHECK (unit_price >= 0),
    reason           text          CHECK (length(reason) <= 500),
    created_at       timestamptz   NOT NULL DEFAULT now(),
    CONSTRAINT stock_movements_operation_fk FOREIGN KEY (tenant_id, operation_id)
        REFERENCES stock_operations (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT stock_movements_item_fk FOREIGN KEY (tenant_id, item_id)
        REFERENCES items (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT stock_movements_from_fk FOREIGN KEY (tenant_id, from_location_id)
        REFERENCES locations (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT stock_movements_to_fk FOREIGN KEY (tenant_id, to_location_id)
        REFERENCES locations (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT stock_movements_direction CHECK (
           (type = 'IN'
                AND from_location_id IS NULL AND to_location_id IS NOT NULL)
        OR (type IN ('OUT', 'SALE', 'INTERNAL_USE')
                AND from_location_id IS NOT NULL AND to_location_id IS NULL)
        OR (type = 'TRANSFER'
                AND from_location_id IS NOT NULL AND to_location_id IS NOT NULL
                AND from_location_id <> to_location_id)
        OR (type = 'ADJUSTMENT'
                AND (from_location_id IS NULL) <> (to_location_id IS NULL))
    ),
    CONSTRAINT stock_movements_adjustment_reason
        CHECK (type <> 'ADJUSTMENT' OR reason IS NOT NULL),
    CONSTRAINT stock_movements_price_only_on_sale
        CHECK (unit_price IS NULL OR type = 'SALE')
);
CREATE INDEX stock_movements_operation_idx ON stock_movements (operation_id);
CREATE INDEX stock_movements_item_idx ON stock_movements (tenant_id, item_id, created_at DESC);
CREATE INDEX stock_movements_from_idx ON stock_movements (tenant_id, from_location_id, created_at DESC)
    WHERE from_location_id IS NOT NULL;
CREATE INDEX stock_movements_to_idx ON stock_movements (tenant_id, to_location_id, created_at DESC)
    WHERE to_location_id IS NOT NULL;

-- The ledger can't be edited or deleted, not even by mistake.
-- Row triggers don't fire on TRUNCATE, so a statement trigger covers it.
CREATE FUNCTION forbid_ledger_changes() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION '% is append-only', TG_TABLE_NAME;
END $$;
CREATE TRIGGER stock_operations_append_only BEFORE UPDATE OR DELETE ON stock_operations
    FOR EACH ROW EXECUTE FUNCTION forbid_ledger_changes();
CREATE TRIGGER stock_operations_no_truncate BEFORE TRUNCATE ON stock_operations
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_ledger_changes();
CREATE TRIGGER stock_movements_append_only BEFORE UPDATE OR DELETE ON stock_movements
    FOR EACH ROW EXECUTE FUNCTION forbid_ledger_changes();
CREATE TRIGGER stock_movements_no_truncate BEFORE TRUNCATE ON stock_movements
    FOR EACH STATEMENT EXECUTE FUNCTION forbid_ledger_changes();
