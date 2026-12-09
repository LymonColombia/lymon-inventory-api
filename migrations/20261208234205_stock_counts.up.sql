CREATE TABLE stock_counts (
    id           uuid        PRIMARY KEY,
    tenant_id    uuid        NOT NULL,
    location_id  uuid        NOT NULL,
    status       text        NOT NULL DEFAULT 'OPEN' CHECK (status IN ('OPEN', 'POSTED', 'CANCELLED')),
    operation_id uuid,
    counted_by   uuid        NOT NULL,
    created_at   timestamptz NOT NULL DEFAULT now(),
    posted_at    timestamptz,
    CONSTRAINT stock_counts_tenant_id_id_key UNIQUE (tenant_id, id),
    CONSTRAINT stock_counts_location_fk FOREIGN KEY (tenant_id, location_id)
        REFERENCES locations (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT stock_counts_operation_fk FOREIGN KEY (tenant_id, operation_id)
        REFERENCES stock_operations (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT stock_counts_posted_at CHECK ((status = 'POSTED') = (posted_at IS NOT NULL)),
    CONSTRAINT stock_counts_operation_only_when_posted CHECK (operation_id IS NULL OR status = 'POSTED')
);
CREATE UNIQUE INDEX stock_counts_one_open_per_location
    ON stock_counts (location_id) WHERE status = 'OPEN';
CREATE UNIQUE INDEX stock_counts_operation_key
    ON stock_counts (operation_id) WHERE operation_id IS NOT NULL;

CREATE TABLE stock_count_lines (
    tenant_id    uuid          NOT NULL,
    count_id     uuid          NOT NULL,
    item_id      uuid          NOT NULL,
    expected_qty numeric(14,3) NOT NULL CHECK (expected_qty >= 0),
    counted_qty  numeric(14,3) CHECK (counted_qty >= 0),
    CONSTRAINT stock_count_lines_pkey PRIMARY KEY (count_id, item_id),
    CONSTRAINT stock_count_lines_count_fk FOREIGN KEY (tenant_id, count_id)
        REFERENCES stock_counts (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT stock_count_lines_item_fk FOREIGN KEY (tenant_id, item_id)
        REFERENCES items (tenant_id, id) ON DELETE RESTRICT
);
