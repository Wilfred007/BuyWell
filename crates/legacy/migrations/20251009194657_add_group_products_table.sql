-- Create group_products join table to connect groups directly with products
-- This replaces the previous items table approach

-- Create a join table for Group-Product associations
CREATE TABLE IF NOT EXISTS group_products (
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (group_id, product_id)
);

-- Create indexes for faster lookups
CREATE INDEX IF NOT EXISTS idx_group_products_group_id ON group_products(group_id);
CREATE INDEX IF NOT EXISTS idx_group_products_product_id ON group_products(product_id);