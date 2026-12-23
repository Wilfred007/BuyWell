-- Catalog keywords and per-user favourites. Owned by the catalog bounded
-- context. Deliberately flat: no store-category link (that taxonomy doesn't
-- exist in this workspace yet), no seed data (taxonomy content is real
-- business data this migration has no authority to invent). `users` is
-- read-only from here (a plain FK), never written.
SET lock_timeout = '5s';

CREATE TABLE keywords (
    id           UUID PRIMARY KEY,
    name         TEXT NOT NULL,
    description  TEXT,
    icon         TEXT,
    is_active    BOOLEAN NOT NULL DEFAULT true,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE keyword_favourites (
    keyword_id   UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    user_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (keyword_id, user_id)
);
