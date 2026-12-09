CREATE TABLE stock_templates (
    id          uuid        PRIMARY KEY,
    tenant_id   uuid        NOT NULL,
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    description text        CHECK (length(description) <= 500),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT stock_templates_tenant_id_id_key UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX stock_templates_tenant_name_key ON stock_templates (tenant_id, lower(name));

CREATE TABLE stock_template_items (
    tenant_id   uuid          NOT NULL,
    template_id uuid          NOT NULL,
    item_id     uuid          NOT NULL,
    target_quantity     numeric(14,3) NOT NULL CHECK (target_quantity > 0),
    CONSTRAINT stock_template_items_pkey PRIMARY KEY (template_id, item_id),
    CONSTRAINT stock_template_items_template_fk FOREIGN KEY (tenant_id, template_id)
        REFERENCES stock_templates (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT stock_template_items_item_fk FOREIGN KEY (tenant_id, item_id)
        REFERENCES items (tenant_id, id) ON DELETE RESTRICT
);
