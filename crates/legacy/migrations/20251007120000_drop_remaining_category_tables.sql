-- Drop remaining category tables from the refactor
-- This migration cleans up any remaining tables from the category system refactor

-- Drop product_categories_new table if it exists
DROP TABLE IF EXISTS product_categories_new CASCADE;

-- Drop store_categories_new table if it exists (in case it wasn't properly dropped)
DROP TABLE IF EXISTS store_categories_new CASCADE;

-- Drop any remaining views or dependent objects
DROP VIEW IF EXISTS product_available_store_categories CASCADE;
DROP VIEW IF EXISTS category_product_mappings CASCADE;

-- Add comment for documentation
COMMENT ON SCHEMA public IS 'Cleaned up remaining category tables from refactor migration';