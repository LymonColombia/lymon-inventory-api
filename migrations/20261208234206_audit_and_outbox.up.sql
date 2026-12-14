CREATE TABLE audit_log (
    id           uuid        PRIMARY KEY,
    tenant_id    uuid        NOT NULL,
    actor_id     uuid        NOT NULL,
    actor_email  text        NOT NULL,
    action       text        NOT NULL,
    entity_type  text        NOT NULL CHECK (entity_type IN ('ITEM', 'CATEGORY', 'SUPPLIER', 'LOCATION',
                                                             'STOCK_TEMPLATE', 'STOCK_LEVEL', 'STOCK_COUNT')),
    entity_id    uuid        NOT NULL,
    before_value jsonb,
    after_value  jsonb,
    ip_address   text,
    created_at   timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX audit_log_entity_idx ON audit_log (tenant_id, entity_type, entity_id, created_at DESC);
CREATE INDEX audit_log_created_idx ON audit_log (tenant_id, created_at DESC);

-- No foreign keys on purpose: an event outlives whatever it describes.
CREATE TABLE outbox_events (
    id              uuid        PRIMARY KEY,
    tenant_id       uuid        NOT NULL,
    type            text        NOT NULL,
    payload         jsonb       NOT NULL,
    attempts        integer     NOT NULL DEFAULT 0,
    last_error      text,
    next_attempt_at timestamptz NOT NULL DEFAULT now(),
    created_at      timestamptz NOT NULL DEFAULT now(),
    delivered_at    timestamptz,
    -- Set when delivery is given up: too many attempts, or the receiver rejected it.
    failed_at       timestamptz,
    CONSTRAINT outbox_events_one_outcome CHECK (delivered_at IS NULL OR failed_at IS NULL)
);
CREATE INDEX outbox_events_pending_idx
    ON outbox_events (next_attempt_at) WHERE delivered_at IS NULL AND failed_at IS NULL;
