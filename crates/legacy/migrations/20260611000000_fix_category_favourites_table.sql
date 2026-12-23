-- Fix category_favourites to use store_category_mappings instead of user_categories

-- Drop the old foreign key constraint
ALTER TABLE category_favourites 
DROP CONSTRAINT IF EXISTS category_favourites_category_id_fkey;

-- Change category_id column type to match store_category_mappings.id (integer)
-- It's already integer, so just add the new foreign key

-- Add new foreign key to store_category_mappings
ALTER TABLE category_favourites
ADD CONSTRAINT category_favourites_category_id_fkey 
FOREIGN KEY (category_id) 
REFERENCES store_category_mappings(id) 
ON DELETE CASCADE;

-- Add comment to clarify the relationship
COMMENT ON TABLE category_favourites IS 'User favourites for system categories (store_category_mappings)';
