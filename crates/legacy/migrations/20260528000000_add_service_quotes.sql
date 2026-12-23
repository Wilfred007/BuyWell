-- Add service quote support to cart system
-- Migration: 20260528000000_add_service_quotes

-- Step 1: Modify cart_items table to support services
ALTER TABLE cart_items 
ADD COLUMN IF NOT EXISTS service_id INTEGER REFERENCES services(id) ON DELETE CASCADE,
ADD COLUMN IF NOT EXISTS is_service BOOLEAN DEFAULT FALSE,
ADD COLUMN IF NOT EXISTS awaiting_quote BOOLEAN DEFAULT FALSE,
ADD COLUMN IF NOT EXISTS quoted_price DECIMAL(10, 2);

-- Make product_id nullable since services don't have products
ALTER TABLE cart_items ALTER COLUMN product_id DROP NOT NULL;

-- Add check constraint to ensure either product_id or service_id is set
ALTER TABLE cart_items 
ADD CONSTRAINT cart_items_product_or_service_check 
CHECK (
    (product_id IS NOT NULL AND service_id IS NULL AND is_service = FALSE) OR
    (product_id IS NULL AND service_id IS NOT NULL AND is_service = TRUE)
);

-- Step 2: Create service_quotes table
CREATE TABLE IF NOT EXISTS service_quotes (
    id SERIAL PRIMARY KEY,
    item_id INTEGER NOT NULL UNIQUE REFERENCES cart_items(id) ON DELETE CASCADE,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    customer_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    vendor_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    quoted_price DECIMAL(10, 2) NOT NULL CHECK (quoted_price >= 0),
    vendor_message TEXT,
    status VARCHAR(50) DEFAULT 'pending' CHECK (status IN ('pending', 'accepted', 'rejected', 'expired')),
    expires_at TIMESTAMP,
    created_at TIMESTAMP DEFAULT NOW(),
    updated_at TIMESTAMP DEFAULT NOW()
);

-- Step 3: Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_service_quotes_item_id ON service_quotes(item_id);
CREATE INDEX IF NOT EXISTS idx_service_quotes_customer_id ON service_quotes(customer_id);
CREATE INDEX IF NOT EXISTS idx_service_quotes_vendor_id ON service_quotes(vendor_id);
CREATE INDEX IF NOT EXISTS idx_service_quotes_store_id ON service_quotes(store_id);
CREATE INDEX IF NOT EXISTS idx_service_quotes_status ON service_quotes(status);
CREATE INDEX IF NOT EXISTS idx_cart_items_service_id ON cart_items(service_id) WHERE service_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_cart_items_awaiting_quote ON cart_items(awaiting_quote) WHERE awaiting_quote = TRUE;

-- Step 4: Add trigger to update updated_at timestamp
CREATE OR REPLACE FUNCTION update_service_quotes_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER service_quotes_updated_at_trigger
    BEFORE UPDATE ON service_quotes
    FOR EACH ROW
    EXECUTE FUNCTION update_service_quotes_updated_at();

-- Step 5: Add comments for documentation
COMMENT ON TABLE service_quotes IS 'Stores vendor quotes for negotiable/hourly services in customer carts';
COMMENT ON COLUMN service_quotes.item_id IS 'Unique reference to cart_items.id - one quote per cart item';
COMMENT ON COLUMN service_quotes.quoted_price IS 'Final price quoted by vendor for this service';
COMMENT ON COLUMN service_quotes.vendor_message IS 'Optional message from vendor explaining the quote';
COMMENT ON COLUMN service_quotes.status IS 'Quote status: pending (awaiting customer), accepted (customer agreed), rejected (customer declined), expired (quote timeout)';
COMMENT ON COLUMN service_quotes.expires_at IS 'Quote expiration timestamp (typically 24 hours from creation)';

COMMENT ON COLUMN cart_items.service_id IS 'Reference to services table when cart item is a service (mutually exclusive with product_id)';
COMMENT ON COLUMN cart_items.is_service IS 'Flag indicating if this cart item is a service (true) or product (false)';
COMMENT ON COLUMN cart_items.awaiting_quote IS 'Flag indicating if this service item is waiting for vendor quote';
COMMENT ON COLUMN cart_items.quoted_price IS 'Cached quoted price from service_quotes table for quick access';
