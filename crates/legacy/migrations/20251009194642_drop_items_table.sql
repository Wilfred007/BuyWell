-- Drop items table and related structures
-- This migration removes the items table and group_items join table
-- as we're moving to a direct product-group relationship

-- Drop the group_items join table first (due to foreign key constraints)
DROP TABLE IF EXISTS group_items;

-- Drop indexes related to items table
DROP INDEX IF EXISTS idx_group_items_group_id;
DROP INDEX IF EXISTS idx_group_items_item_id;

-- Drop the items table
DROP TABLE IF EXISTS items;