CREATE TABLE locations (
    id                       uuid        PRIMARY KEY,
    tenant_id                uuid        NOT NULL,
    parent_id                uuid,
    kind                     text        NOT NULL
        CHECK (kind IN ('SITE', 'SPACE', 'STORAGE', 'POINT_OF_SALE')),
    subtype                  text        CHECK (subtype = upper(subtype) AND length(subtype) <= 50),
    name                     text        NOT NULL CHECK (length(name) BETWEEN 1 AND 120),
    code                     text        CHECK (length(code) <= 50),
    external_source          text        CHECK (length(external_source) <= 50),
    external_type            text        CHECK (length(external_type) <= 50),
    external_id              text        CHECK (length(external_id) <= 100),
    restock_from_location_id uuid,
    is_active                boolean     NOT NULL DEFAULT true,
    created_at               timestamptz NOT NULL DEFAULT now(),
    updated_at               timestamptz NOT NULL DEFAULT now(),
    deleted_at               timestamptz,
    CONSTRAINT locations_tenant_id_id_key UNIQUE (tenant_id, id),
    CONSTRAINT locations_parent_fk FOREIGN KEY (tenant_id, parent_id)
        REFERENCES locations (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT locations_restock_from_fk FOREIGN KEY (tenant_id, restock_from_location_id)
        REFERENCES locations (tenant_id, id) ON DELETE RESTRICT,
    CONSTRAINT locations_not_own_parent CHECK (parent_id <> id),
    CONSTRAINT locations_not_own_restock_source CHECK (restock_from_location_id <> id),
    CONSTRAINT locations_external_ref_complete
        CHECK (num_nulls(external_source, external_type, external_id) IN (0, 3))
);
CREATE UNIQUE INDEX locations_external_ref_key
    ON locations (tenant_id, external_source, external_type, external_id)
    WHERE deleted_at IS NULL AND external_id IS NOT NULL;
CREATE INDEX locations_parent_idx ON locations (tenant_id, parent_id);
