-- Client discovery data that was previously owned by legacy route-local
-- tables and Typesense documents. These relations keep canonical ownership
-- in Postgres while search indexes remain replaceable read models.
SET lock_timeout = '5s';

ALTER TABLE keywords
    ADD COLUMN store_category_id UUID REFERENCES store_categories(id) ON DELETE SET NULL;

ALTER TABLE stores
    ADD COLUMN latitude NUMERIC(10,8),
    ADD COLUMN longitude NUMERIC(11,8),
    ADD CONSTRAINT stores_coordinates_pair_check
        CHECK ((latitude IS NULL) = (longitude IS NULL)),
    ADD CONSTRAINT stores_latitude_range_check
        CHECK (latitude IS NULL OR latitude BETWEEN -90 AND 90),
    ADD CONSTRAINT stores_longitude_range_check
        CHECK (longitude IS NULL OR longitude BETWEEN -180 AND 180);

CREATE TABLE keyword_store_assignments (
    keyword_id      UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    store_id        UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    relevance_score NUMERIC(5,4) NOT NULL DEFAULT 1 CHECK (relevance_score BETWEEN 0 AND 1),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (keyword_id, store_id)
);

CREATE TABLE keyword_product_assignments (
    keyword_id      UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    product_id      UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    relevance_score NUMERIC(5,4) NOT NULL DEFAULT 1 CHECK (relevance_score BETWEEN 0 AND 1),
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (keyword_id, product_id)
);

CREATE TABLE keyword_analytics (
    keyword_id       UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    recorded_on      DATE NOT NULL DEFAULT CURRENT_DATE,
    view_count       BIGINT NOT NULL DEFAULT 0 CHECK (view_count >= 0),
    click_count      BIGINT NOT NULL DEFAULT 0 CHECK (click_count >= 0),
    search_count     BIGINT NOT NULL DEFAULT 0 CHECK (search_count >= 0),
    conversion_count BIGINT NOT NULL DEFAULT 0 CHECK (conversion_count >= 0),
    PRIMARY KEY (keyword_id, recorded_on)
);

CREATE TABLE keyword_suggestions (
    id                   UUID PRIMARY KEY,
    user_id              UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name                 TEXT NOT NULL,
    description          TEXT,
    store_category_id    UUID NOT NULL REFERENCES store_categories(id),
    suggested_store_ids  UUID[] NOT NULL DEFAULT '{}',
    status               TEXT NOT NULL DEFAULT 'pending'
                         CHECK (status IN ('pending', 'approved', 'rejected')),
    created_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE store_category_favourites (
    user_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    category_id UUID NOT NULL REFERENCES store_categories(id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, category_id)
);
