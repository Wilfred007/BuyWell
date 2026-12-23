-- Create tables for product-related groups relationships

-- Table to store product complimentary groups
CREATE TABLE IF NOT EXISTS product_complimentary_groups (
    id SERIAL PRIMARY KEY,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id),
    min_selections INTEGER NOT NULL DEFAULT 0,
    max_selections INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Add index for faster lookup
CREATE INDEX IF NOT EXISTS product_complimentary_groups_product_id_idx ON product_complimentary_groups(product_id);
CREATE INDEX IF NOT EXISTS product_complimentary_groups_group_id_idx ON product_complimentary_groups(group_id);

-- Table to store product extras groups
CREATE TABLE IF NOT EXISTS product_extras_groups (
    id SERIAL PRIMARY KEY,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Add index for faster lookup
CREATE INDEX IF NOT EXISTS product_extras_groups_product_id_idx ON product_extras_groups(product_id);
CREATE INDEX IF NOT EXISTS product_extras_groups_group_id_idx ON product_extras_groups(group_id);