-- Update foreign key constraints to allow product deletion while preserving historical snapshots

-- 1. instant_product_messages
-- saved_product_id is already nullable
ALTER TABLE instant_product_messages
DROP CONSTRAINT IF EXISTS instant_product_messages_saved_product_id_fkey;

ALTER TABLE instant_product_messages
ADD CONSTRAINT instant_product_messages_saved_product_id_fkey 
FOREIGN KEY (saved_product_id) REFERENCES products(id) ON DELETE SET NULL;


-- 2. order_items
-- First make product_id nullable to support SET NULL
ALTER TABLE order_items 
ALTER COLUMN product_id DROP NOT NULL;

ALTER TABLE order_items
DROP CONSTRAINT IF EXISTS fk_order_items_product;

ALTER TABLE order_items
ADD CONSTRAINT fk_order_items_product 
FOREIGN KEY (product_id) REFERENCES products(id) ON DELETE SET NULL;


-- 3. order_edit_proposal_items
-- First make product_id nullable to support SET NULL
ALTER TABLE order_edit_proposal_items 
ALTER COLUMN product_id DROP NOT NULL;

ALTER TABLE order_edit_proposal_items
DROP CONSTRAINT IF EXISTS order_edit_proposal_items_product_id_fkey;

ALTER TABLE order_edit_proposal_items
ADD CONSTRAINT order_edit_proposal_items_product_id_fkey 
FOREIGN KEY (product_id) REFERENCES products(id) ON DELETE SET NULL;
