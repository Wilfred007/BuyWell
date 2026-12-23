-- Add store_id column to product_categories table to support store-specific categories
ALTER TABLE product_categories 
ADD COLUMN store_id UUID REFERENCES stores(id) ON DELETE CASCADE;

-- Add is_custom column to distinguish between predefined and custom categories
ALTER TABLE product_categories 
ADD COLUMN is_custom BOOLEAN NOT NULL DEFAULT false;

-- Update existing categories to mark them as non-custom (predefined)
UPDATE product_categories SET is_custom = false WHERE store_id IS NULL;

-- Create index for better performance on store-specific category queries
CREATE INDEX IF NOT EXISTS idx_product_categories_store_id ON product_categories(store_id);
CREATE INDEX IF NOT EXISTS idx_product_categories_is_custom ON product_categories(is_custom);
CREATE INDEX IF NOT EXISTS idx_product_categories_store_custom ON product_categories(store_id, is_custom);

-- Add constraint to ensure custom categories must have a store_id
ALTER TABLE product_categories 
ADD CONSTRAINT chk_custom_category_store_id 
CHECK ((is_custom = false AND store_id IS NULL) OR (is_custom = true AND store_id IS NOT NULL));

-- Add unique constraint for category names within a store (including global categories)
CREATE UNIQUE INDEX idx_product_categories_unique_name_per_store 
ON product_categories(COALESCE(store_id, '00000000-0000-0000-0000-000000000000'::uuid), LOWER(name));

-- Add comments
COMMENT ON COLUMN product_categories.store_id IS 'Store ID for custom categories, NULL for global predefined categories';
COMMENT ON COLUMN product_categories.is_custom IS 'Flag to distinguish between predefined (false) and custom (true) categories';
COMMENT ON INDEX idx_product_categories_unique_name_per_store IS 'Ensures category names are unique within each store scope';

-- Create a view for easy querying of all product categories
CREATE OR REPLACE VIEW store_available_product_categories AS
SELECT 
    pc.id,
    pc.name,
    pc.store_id,
    pc.is_custom,
    pc.created_at,
    pc.updated_at,
    CASE 
        WHEN pc.store_id IS NULL THEN 'global'
        ELSE 'custom'
    END as category_type
FROM product_categories pc;

COMMENT ON VIEW store_available_product_categories IS 'View showing all product categories (global + store-specific)';