-- Add service support to order_items table
-- Migration: 20260608000000_add_service_support_to_orders

-- Add service_id column to order_items
ALTER TABLE order_items 
ADD COLUMN IF NOT EXISTS service_id INTEGER REFERENCES services(id) ON DELETE SET NULL;

-- Add index for performance
CREATE INDEX IF NOT EXISTS idx_order_items_service_id ON order_items(service_id) WHERE service_id IS NOT NULL;

-- Add comment for documentation
COMMENT ON COLUMN order_items.service_id IS 'Reference to services table when order item is a service (mutually exclusive with product_id)';
