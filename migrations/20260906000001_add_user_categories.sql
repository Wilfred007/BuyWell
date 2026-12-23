-- A user's own private categories (D15). Distinct from `catalog_categories`
-- (D13, migration 20260904000003, the shared platform taxonomy) and from
-- `product_groups` (D14, migration 20260904000007, a store's own product
-- groupings): a user category is personal, cross-store, and never surfaced
-- as a public foreign key on anything another user can see — see that
-- migration's own comment, which reserved this separation for D15.
SET lock_timeout = '5s';

CREATE TABLE user_categories (
    id             UUID PRIMARY KEY,
    user_id        UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name           TEXT NOT NULL,
    description    TEXT,
    icon_media_id  UUID REFERENCES media(id) ON DELETE SET NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, name)
);

CREATE INDEX idx_user_categories_user_id ON user_categories (user_id);
