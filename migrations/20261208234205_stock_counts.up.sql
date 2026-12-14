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
    -- Idempotency-Key of the request that recorded counted_qty.
    request_key  text          CHECK (length(request_key) BETWEEN 1 AND 200),
    CONSTRAINT stock_count_lines_pkey PRIMARY KEY (count_id, item_id),
    CONSTRAINT stock_count_lines_key_when_counted CHECK ((counted_qty IS NULL) = (request_key IS NULL)),
    CONSTRAINT stock_count_lines_count_fk FOREIGN KEY (tenant_id, count_id)
        REFERENCES stock_counts (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT stock_count_lines_item_fk FOREIGN KEY (tenant_id, item_id)
        REFERENCES items (tenant_id, id) ON DELETE RESTRICT
);

-- Lines are frozen once their count is posted or cancelled, and never move to
-- another count. FOR SHARE waits for a posting in progress, so a line can't
-- slip in while the count is posted.
CREATE FUNCTION forbid_closed_count_changes() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    line_count_id uuid := CASE WHEN TG_OP = 'INSERT' THEN NEW.count_id ELSE OLD.count_id END;
    count_status  text;
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.count_id IS DISTINCT FROM OLD.count_id THEN
        RAISE EXCEPTION 'a count line can''t move to another count';
    END IF;
    SELECT status INTO count_status FROM stock_counts WHERE id = line_count_id FOR SHARE;
    -- No row means the count itself is being deleted, which cascades here.
    IF count_status <> 'OPEN' THEN
        RAISE EXCEPTION 'count % is %', line_count_id, count_status;
    END IF;
    RETURN CASE WHEN TG_OP = 'DELETE' THEN OLD ELSE NEW END;
END $$;
CREATE TRIGGER stock_count_lines_only_when_open BEFORE INSERT OR UPDATE OR DELETE ON stock_count_lines
    FOR EACH ROW EXECUTE FUNCTION forbid_closed_count_changes();
