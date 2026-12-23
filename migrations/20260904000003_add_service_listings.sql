-- Canonical service listings and shared catalog categories. Legacy attached
-- both products and services to user-owned private categories, then exposed
-- every category publicly. The new model separates platform catalog taxonomy
-- from D15's future personal-category mappings so private data is never used
-- as a public foreign key.
SET lock_timeout = '5s';

CREATE TABLE catalog_categories (
    id             UUID PRIMARY KEY,
    name           TEXT NOT NULL UNIQUE,
    description    TEXT,
    icon_media_id  UUID REFERENCES media(id) ON DELETE SET NULL,
    is_active      BOOLEAN NOT NULL DEFAULT true,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE services (
    id            UUID PRIMARY KEY,
    store_id      UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    category_id   UUID NOT NULL REFERENCES catalog_categories(id),
    name          TEXT NOT NULL,
    description   TEXT,
    price_amount  NUMERIC(20,4) NOT NULL CHECK (price_amount > 0),
    is_active     BOOLEAN NOT NULL DEFAULT true,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE service_media (
    service_id  UUID NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    media_id    UUID NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    position    SMALLINT NOT NULL CHECK (position BETWEEN 0 AND 4),
    PRIMARY KEY (service_id, media_id),
    UNIQUE (service_id, position)
);

-- A deliberately small shared starting taxonomy. D14 may enrich metadata and
-- mappings, but must retain this table and these stable ids. "Other" keeps a
-- valid path available while legacy private categories are reconciled in D15.
INSERT INTO catalog_categories (id, name, description) VALUES
    ('10000000-0000-4000-8000-000000000001', 'Automotive', 'Vehicle maintenance and related services'),
    ('10000000-0000-4000-8000-000000000002', 'Beauty & Wellness', 'Personal care, beauty, and wellness services'),
    ('10000000-0000-4000-8000-000000000003', 'Education & Training', 'Lessons, coaching, and professional training'),
    ('10000000-0000-4000-8000-000000000004', 'Events & Entertainment', 'Event support and entertainment services'),
    ('10000000-0000-4000-8000-000000000005', 'Home Services', 'Repairs, cleaning, and household services'),
    ('10000000-0000-4000-8000-000000000006', 'Professional Services', 'Business and independent professional services'),
    ('10000000-0000-4000-8000-000000000007', 'Technology', 'Technical support and digital services'),
    ('10000000-0000-4000-8000-000000000008', 'Other', 'Services not yet represented by a more specific category');
