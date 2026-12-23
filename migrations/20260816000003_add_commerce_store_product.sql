-- Commerce: stores, weekly hours, team membership, and products (Phase 11
-- slice 1 — Store/Product only; Order/Cart/Escrow is a later migration).
-- store_type/status/role are plain TEXT, matching users.status/role's own
-- convention in this workspace, not a native Postgres ENUM — see spec
-- 2026-08-16-commerce-store-product.md and this plan's "Migration convention
-- correction" note for why.
SET lock_timeout = '5s';

CREATE TABLE stores (
    id             UUID PRIMARY KEY,
    owner_user_id  UUID NOT NULL REFERENCES users(id),
    name           TEXT NOT NULL,
    description    TEXT,
    store_type     TEXT NOT NULL,
    status         TEXT NOT NULL DEFAULT 'active',
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_stores_owner_user_id ON stores (owner_user_id);

CREATE TABLE store_hours (
    store_id     UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    day_of_week  SMALLINT NOT NULL,
    open_time    TIME,
    close_time   TIME,
    PRIMARY KEY (store_id, day_of_week)
);

CREATE TABLE store_team_members (
    store_id    UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users(id),
    role        TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (store_id, user_id)
);

CREATE TABLE products (
    id           UUID PRIMARY KEY,
    store_id     UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    description  TEXT,
    price_amount NUMERIC(20,4) NOT NULL,
    is_active    BOOLEAN NOT NULL DEFAULT true,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_products_store_id ON products (store_id);
