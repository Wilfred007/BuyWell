-- Migration to rename all keyword-related tables and fields to labels
-- This maintains all functionality while changing the naming convention

-- 1. Rename the main keywords table to labels
ALTER TABLE keywords RENAME TO labels;

-- 2. Rename the keyword_text column to label_text in the labels table
ALTER TABLE labels RENAME COLUMN keyword_text TO label_text;

-- 3. Rename store_keywords table to store_labels
ALTER TABLE store_keywords RENAME TO store_labels;

-- 4. Rename keyword_id column to label_id in store_labels table
ALTER TABLE store_labels RENAME COLUMN keyword_id TO label_id;

-- 5. Rename product_keywords table to product_labels
ALTER TABLE product_keywords RENAME TO product_labels;

-- 6. Rename keyword_id column to label_id in product_labels table
ALTER TABLE product_labels RENAME COLUMN keyword_id TO label_id;

-- 7. Rename product_image_keywords table to product_image_labels
ALTER TABLE product_image_keywords RENAME TO product_image_labels;

-- 8. Rename keyword_id column to label_id in product_image_labels table
ALTER TABLE product_image_labels RENAME COLUMN keyword_id TO label_id;

-- 9. Rename keyword_performance table to label_performance
ALTER TABLE keyword_performance RENAME TO label_performance;

-- 10. Rename keyword_id column to label_id in label_performance table
ALTER TABLE label_performance RENAME COLUMN keyword_id TO label_id;

-- 11. Rename keyword-related columns in label_performance table
ALTER TABLE label_performance RENAME COLUMN keyword_conversion_rate TO label_conversion_rate;
ALTER TABLE label_performance RENAME COLUMN keyword_effectiveness_score TO label_effectiveness_score;

-- 12. Rename category_keywords table to category_labels
ALTER TABLE category_keywords RENAME TO category_labels;

-- 13. Rename keyword column to label in category_labels table
ALTER TABLE category_labels RENAME COLUMN keyword TO label;

-- Update indexes to reflect new table and column names
-- Note: PostgreSQL automatically renames indexes when tables are renamed,
-- but we'll explicitly rename them for clarity

-- Rename indexes for labels table (formerly keywords)
ALTER INDEX IF EXISTS idx_keywords_text RENAME TO idx_labels_text;

-- Rename indexes for product_labels table (formerly product_keywords)
ALTER INDEX IF EXISTS idx_product_keywords_product_id RENAME TO idx_product_labels_product_id;
ALTER INDEX IF EXISTS idx_product_keywords_keyword_id RENAME TO idx_product_labels_label_id;

-- Rename indexes for product_image_labels table (formerly product_image_keywords)
ALTER INDEX IF EXISTS idx_product_image_keywords_product_image_id RENAME TO idx_product_image_labels_product_image_id;
ALTER INDEX IF EXISTS idx_product_image_keywords_keyword_id RENAME TO idx_product_image_labels_label_id;

-- Rename indexes for store_labels table (formerly store_keywords)
ALTER INDEX IF EXISTS idx_store_keywords_store_id RENAME TO idx_store_labels_store_id;
ALTER INDEX IF EXISTS idx_store_keywords_keyword_id RENAME TO idx_store_labels_label_id;
ALTER INDEX IF EXISTS idx_store_keywords_assignment_type RENAME TO idx_store_labels_assignment_type;
ALTER INDEX IF EXISTS idx_store_keywords_active RENAME TO idx_store_labels_active;

-- Update foreign key constraint names to reflect new table names
-- Note: PostgreSQL automatically updates constraint names when tables are renamed,
-- but the constraint references will be updated automatically

-- Add comments to document the changes
COMMENT ON TABLE labels IS 'Renamed from keywords table - stores unique labels extracted from images and assigned to stores';
COMMENT ON TABLE store_labels IS 'Renamed from store_keywords table - links stores with labels (many-to-many)';
COMMENT ON TABLE product_labels IS 'Renamed from product_keywords table - links products to labels (many-to-many)';
COMMENT ON TABLE product_image_labels IS 'Renamed from product_image_keywords table - links specific product images to labels (many-to-many)';
COMMENT ON TABLE label_performance IS 'Renamed from keyword_performance table - tracks performance metrics for labels assigned to stores';
COMMENT ON TABLE category_labels IS 'Renamed from category_keywords table - stores predefined labels for product categories';