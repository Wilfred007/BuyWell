-- Remove image_id column from products table
ALTER TABLE products DROP COLUMN IF EXISTS image_id;