-- Create escrow_holdings table to track held funds
CREATE TABLE IF NOT EXISTS escrow_holdings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    order_id UUID NOT NULL,
    buyer_id UUID NOT NULL,
    seller_id UUID NOT NULL,
    amount DOUBLE PRECISION NOT NULL,
    release_type VARCHAR(20) NOT NULL, -- 'instant', 'on_delivery', 'custom_date'
    release_date TIMESTAMP WITH TIME ZONE, -- NULL for instant/on_delivery, set for custom_date
    status VARCHAR(20) NOT NULL DEFAULT 'pending', -- 'pending', 'released', 'disputed', 'cancelled'
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    released_at TIMESTAMP WITH TIME ZONE,
    FOREIGN KEY (order_id) REFERENCES orders(id) ON DELETE CASCADE,
    FOREIGN KEY (buyer_id) REFERENCES users(id),
    FOREIGN KEY (seller_id) REFERENCES users(id)
);

-- Add escrow fields to orders table
ALTER TABLE orders 
ADD COLUMN IF NOT EXISTS escrow_release_type VARCHAR(20) DEFAULT 'instant', -- 'instant', 'on_delivery', 'custom_date'
ADD COLUMN IF NOT EXISTS escrow_release_date TIMESTAMP WITH TIME ZONE; -- for custom_date option

-- Create indexes for efficient queries
CREATE INDEX IF NOT EXISTS idx_escrow_holdings_order_id ON escrow_holdings(order_id);
CREATE INDEX IF NOT EXISTS idx_escrow_holdings_buyer_id ON escrow_holdings(buyer_id);
CREATE INDEX IF NOT EXISTS idx_escrow_holdings_seller_id ON escrow_holdings(seller_id);
CREATE INDEX IF NOT EXISTS idx_escrow_holdings_status ON escrow_holdings(status);
CREATE INDEX IF NOT EXISTS idx_escrow_holdings_release_date ON escrow_holdings(release_date) WHERE release_date IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_orders_escrow_release_type ON orders(escrow_release_type);
CREATE INDEX IF NOT EXISTS idx_orders_escrow_release_date ON orders(escrow_release_date) WHERE escrow_release_date IS NOT NULL;

