-- Update service_quotes table for client-side cart architecture
-- Migration: 20260602000000_update_service_quotes_for_client_cart

-- Step 1: Drop the old unique constraint on item_id
ALTER TABLE service_quotes DROP CONSTRAINT IF EXISTS service_quotes_item_id_key;
DROP INDEX IF EXISTS idx_service_quotes_item_id;

-- Step 2: Rename item_id to cart_item_id for clarity
ALTER TABLE service_quotes RENAME COLUMN item_id TO cart_item_id;

-- Step 3: Remove foreign key constraint since cart is now client-side
ALTER TABLE service_quotes DROP CONSTRAINT IF EXISTS service_quotes_item_id_fkey;

-- Step 4: Change cart_item_id to allow non-unique values (same ID across different customers)
-- Add composite unique constraint instead
ALTER TABLE service_quotes 
ADD CONSTRAINT service_quotes_cart_customer_store_unique 
UNIQUE (cart_item_id, customer_id, store_id);

-- Step 5: Add final_price column (alias for quoted_price for API consistency)
ALTER TABLE service_quotes 
ADD COLUMN IF NOT EXISTS final_price DECIMAL(10, 2);

-- Copy quoted_price to final_price for existing records
UPDATE service_quotes SET final_price = quoted_price WHERE final_price IS NULL;

-- Make final_price NOT NULL
ALTER TABLE service_quotes ALTER COLUMN final_price SET NOT NULL;

-- Step 6: Re-create indexes
CREATE INDEX idx_service_quotes_cart_item_id ON service_quotes(cart_item_id);
CREATE INDEX idx_service_quotes_customer_store ON service_quotes(customer_id, store_id);
CREATE INDEX idx_service_quotes_service_id ON service_quotes(service_id);

-- Step 7: Update comments
COMMENT ON TABLE service_quotes IS 'Stores vendor quotes for negotiable/hourly services. Cart state lives on client-side, quotes live on backend.';
COMMENT ON COLUMN service_quotes.cart_item_id IS 'Client-side cart item ID - not unique across customers';
COMMENT ON COLUMN service_quotes.final_price IS 'Final locked price quoted by vendor for this service (same as quoted_price)';
