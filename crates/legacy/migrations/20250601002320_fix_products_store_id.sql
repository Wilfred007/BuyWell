-- Migration to fix store_id type in products table
ALTER TABLE products 
DROP CONSTRAINT IF EXISTS products_store_id_fkey;

ALTER TABLE products 
ALTER COLUMN store_id TYPE uuid USING store_id::text::uuid;

ALTER TABLE products 
ADD CONSTRAINT products_store_id_fkey 
FOREIGN KEY (store_id) REFERENCES stores(id);

CREATE INDEX IF NOT EXISTS products_store_id_idx ON products USING btree (store_id);