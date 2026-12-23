-- Store-scoped product groups (e.g. "Combo meals", "New arrivals").
-- Deliberately separate from `catalog_categories` (D13, migration
-- 20260904000003): that table is the shared, platform-managed taxonomy with
-- a globally-unique name. A group here is private to its store and must not
-- collide with another store's group of the same name.
SET lock_timeout = '5s';

CREATE TABLE product_groups (
    id          UUID PRIMARY KEY,
    store_id    UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (store_id, name)
);

CREATE TABLE product_group_members (
    group_id    UUID NOT NULL REFERENCES product_groups(id) ON DELETE CASCADE,
    product_id  UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, product_id)
);

CREATE INDEX idx_product_group_members_product_id ON product_group_members (product_id);
