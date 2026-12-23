-- Product-to-group attachments for required complimentary selections and
-- optional extras. Both use the product/group pair as their identity, matching
-- the composite-key assignment pattern used by store categories.
SET lock_timeout = '5s';

CREATE TABLE product_complimentary_groups (
    product_id      UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    group_id        UUID NOT NULL REFERENCES product_groups(id) ON DELETE CASCADE,
    min_selections  INTEGER NOT NULL,
    max_selections  INTEGER NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (product_id, group_id)
);

CREATE TABLE product_extras_groups (
    product_id  UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    group_id    UUID NOT NULL REFERENCES product_groups(id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (product_id, group_id)
);

CREATE INDEX idx_product_complimentary_groups_group_id
    ON product_complimentary_groups (group_id);

CREATE INDEX idx_product_extras_groups_group_id
    ON product_extras_groups (group_id);
