-- Link keywords to store categories instead of using free-form category strings
-- This migration:
-- 1. Adds store_category_id to keywords table
-- 2. For each unique keyword category, checks if it exists in store_category_mappings
-- 3. Creates missing categories in store_category_mappings
-- 4. Updates all keywords with the correct store_category_id
-- 5. Removes the old category column

-- Step 1: Add store_category_id column (nullable initially)
ALTER TABLE keywords 
ADD COLUMN store_category_id INTEGER REFERENCES store_category_mappings(id) ON DELETE RESTRICT;

-- Step 2: Create a function to get or create a store category
CREATE OR REPLACE FUNCTION get_or_create_store_category(category_name TEXT)
RETURNS INTEGER AS $$
DECLARE
    category_id INTEGER;
BEGIN
    -- Try to find existing category (case-insensitive)
    SELECT id INTO category_id
    FROM store_category_mappings
    WHERE LOWER(name) = LOWER(category_name)
    LIMIT 1;
    
    -- If not found, create it
    IF category_id IS NULL THEN
        INSERT INTO store_category_mappings (name)
        VALUES (category_name)
        RETURNING id INTO category_id;
    END IF;
    
    RETURN category_id;
END;
$$ LANGUAGE plpgsql;

-- Step 3: Update all keywords with store_category_id
-- For each unique category value, get or create the store category, then update keywords
DO $$
DECLARE
    keyword_category RECORD;
    cat_id INTEGER;
BEGIN
    -- Loop through all unique keyword categories
    FOR keyword_category IN 
        SELECT DISTINCT category 
        FROM keywords 
        WHERE category IS NOT NULL
    LOOP
        -- Get or create the store category
        SELECT get_or_create_store_category(keyword_category.category) INTO cat_id;
        
        -- Update all keywords with this category
        UPDATE keywords
        SET store_category_id = cat_id
        WHERE category = keyword_category.category;
        
        RAISE NOTICE 'Mapped keyword category "%" to store_category_id %', keyword_category.category, cat_id;
    END LOOP;
END $$;

-- Step 4: Handle any keywords with NULL category (set to a default)
-- Create a default "General" category if needed and assign it to NULL categories
DO $$
DECLARE
    general_cat_id INTEGER;
BEGIN
    -- Get or create "General" category
    SELECT get_or_create_store_category('General') INTO general_cat_id;
    
    -- Update any keywords that still have NULL store_category_id
    UPDATE keywords
    SET store_category_id = general_cat_id
    WHERE store_category_id IS NULL;
    
    RAISE NOTICE 'Assigned default "General" category to keywords with NULL category';
END $$;

-- Step 5: Make store_category_id NOT NULL
ALTER TABLE keywords
ALTER COLUMN store_category_id SET NOT NULL;

-- Step 6: Drop the old category column and its index
DROP INDEX IF EXISTS idx_keywords_category;
ALTER TABLE keywords DROP COLUMN category;

-- Step 7: Create index on store_category_id for performance
CREATE INDEX IF NOT EXISTS idx_keywords_store_category_id ON keywords(store_category_id);

-- Step 8: Clean up the helper function
DROP FUNCTION IF EXISTS get_or_create_store_category(TEXT);

-- Add comment
COMMENT ON COLUMN keywords.store_category_id IS 'References store_category_mappings - keywords are now organized by store categories';

