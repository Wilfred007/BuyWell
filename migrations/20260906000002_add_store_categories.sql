-- Store business-type taxonomy (e.g. "Restaurant", "Pharmacy"), admin-curated.
-- A fresh table, not a port of legacy's `store_category_mappings` — that name
-- was recycled across three schema rewrites (2025-09-23, 2025-10-07) and its
-- ids no longer mean what they meant when a store picked one (see
-- 20260810120200_purge_stale_store_category_assignments.sql in
-- crates/legacy/migrations for the resulting production data-corruption
-- incident). Store category ids here are minted fresh UUIDs.
--
-- Deliberately separate from `catalog_categories` (D13, migration
-- 20260904000003): that table classifies a store's products/services, this
-- one classifies the store itself. Assignment is **system categories only**
-- — legacy's `store_category_assignments.category_type = 'user'` half
-- (a store owner's own private category on a public listing) is confirmed to
-- have zero production rows and is excluded from legacy's own public-routing
-- view (`category_public_stores` filters `category_type = 'system'`), so it
-- carries no live behavior to preserve.
SET lock_timeout = '5s';

CREATE TABLE store_categories (
    id             UUID PRIMARY KEY,
    name           TEXT NOT NULL UNIQUE,
    description    TEXT,
    icon_media_id  UUID REFERENCES media(id) ON DELETE SET NULL,
    is_active      BOOLEAN NOT NULL DEFAULT true,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE store_category_assignments (
    store_id     UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    category_id  UUID NOT NULL REFERENCES store_categories(id) ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (store_id, category_id)
);

CREATE INDEX idx_store_category_assignments_category_id
    ON store_category_assignments (category_id);
