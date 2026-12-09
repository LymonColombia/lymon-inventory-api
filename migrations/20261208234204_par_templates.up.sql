CREATE TABLE par_templates (
    id          uuid        PRIMARY KEY,
    tenant_id   uuid        NOT NULL,
    name        text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    description text        CHECK (length(description) <= 500),
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT par_templates_tenant_id_id_key UNIQUE (tenant_id, id)
);
CREATE UNIQUE INDEX par_templates_tenant_name_key ON par_templates (tenant_id, lower(name));

CREATE TABLE par_template_lines (
    tenant_id   uuid          NOT NULL,
    template_id uuid          NOT NULL,
    item_id     uuid          NOT NULL,
    par_qty     numeric(14,3) NOT NULL CHECK (par_qty > 0),
    CONSTRAINT par_template_lines_pkey PRIMARY KEY (template_id, item_id),
    CONSTRAINT par_template_lines_template_fk FOREIGN KEY (tenant_id, template_id)
        REFERENCES par_templates (tenant_id, id) ON DELETE CASCADE,
    CONSTRAINT par_template_lines_item_fk FOREIGN KEY (tenant_id, item_id)
        REFERENCES items (tenant_id, id) ON DELETE RESTRICT
);
