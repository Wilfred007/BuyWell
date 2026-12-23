-- A user's favourited store-taxonomy categories (D15). Targets the new
-- `store_categories` table (migration 20260906000002), not legacy's
-- `category_favourites`/`store_category_mappings` pairing — that legacy
-- table's category ids no longer mean what they meant when a favourite was
-- recorded (see 20260906000002's own comment on the mapping-table history).
-- Same shape as `keyword_favourites` (migration 20260805000003): a flat
-- composite-key edge table, no synthetic id.
SET lock_timeout = '5s';

CREATE TABLE category_favourites (
    category_id  UUID NOT NULL REFERENCES store_categories(id) ON DELETE CASCADE,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (category_id, user_id)
);
