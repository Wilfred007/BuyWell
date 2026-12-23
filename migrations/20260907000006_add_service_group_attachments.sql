-- Service-side twin of product_complimentary_groups/product_extras_groups
-- (migration 20260907000001). A service's complimentary/extras selection
-- still picks from a product_groups row, matching legacy's
-- service_complimentary_groups (which also joins groups/group_products, not
-- a service-only concept) — see ServiceComplimentaryGroup's domain doc.
SET lock_timeout = '5s';

CREATE TABLE service_complimentary_groups (
    service_id      UUID NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    group_id        UUID NOT NULL REFERENCES product_groups(id) ON DELETE CASCADE,
    min_selections  INTEGER NOT NULL,
    max_selections  INTEGER NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (service_id, group_id)
);

CREATE INDEX idx_service_complimentary_groups_group_id
    ON service_complimentary_groups (group_id);

CREATE TABLE service_extras_groups (
    service_id  UUID NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    group_id    UUID NOT NULL REFERENCES product_groups(id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (service_id, group_id)
);

CREATE INDEX idx_service_extras_groups_group_id
    ON service_extras_groups (group_id);
