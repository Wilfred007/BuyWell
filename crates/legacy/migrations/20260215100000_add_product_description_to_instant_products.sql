-- Add product_description column to instant_product_messages (optional)
ALTER TABLE instant_product_messages
ADD COLUMN IF NOT EXISTS product_description TEXT;

COMMENT ON COLUMN instant_product_messages.product_description IS 'Optional product description for instant product offers';
