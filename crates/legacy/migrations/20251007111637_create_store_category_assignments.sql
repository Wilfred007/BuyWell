-- Create junction table for store-category assignments
-- This table creates a many-to-many relationship between stores and store categories

CREATE TABLE store_category_assignments (
    id SERIAL PRIMARY KEY,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES store_category_mappings(id) ON DELETE CASCADE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    UNIQUE(store_id, category_id)
);

-- Create indexes for better performance
CREATE INDEX IF NOT EXISTS idx_store_category_assignments_store_id ON store_category_assignments(store_id);
CREATE INDEX IF NOT EXISTS idx_store_category_assignments_category_id ON store_category_assignments(category_id);

-- Add comments for documentation
COMMENT ON TABLE store_category_assignments IS 'Many-to-many relationship between stores and store categories';
COMMENT ON COLUMN store_category_assignments.store_id IS 'Reference to the store';
COMMENT ON COLUMN store_category_assignments.category_id IS 'Reference to the store category from store_category_mappings';