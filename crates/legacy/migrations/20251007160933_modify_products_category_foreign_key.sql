-- Migration to modify products.category_id to reference user_categories instead of product_categories
-- This allows products to be linked to user-created categories

-- First, drop the existing foreign key constraint
ALTER TABLE products DROP CONSTRAINT IF EXISTS products_category_id_fkey;

-- Add new foreign key constraint to reference user_categories
ALTER TABLE products 
ADD CONSTRAINT products_category_id_fkey 
FOREIGN KEY (category_id) REFERENCES user_categories(id);