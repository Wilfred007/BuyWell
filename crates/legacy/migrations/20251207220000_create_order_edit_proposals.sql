-- Create order edit proposals system
-- This allows stores to propose changes to orders, requiring user approval

-- ============================================================================
-- 1. Main proposals table
-- ============================================================================
CREATE TABLE IF NOT EXISTS order_edit_proposals (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    proposed_by_user_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    status VARCHAR(20) NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected', 'expired')),
    proposed_changes JSONB NOT NULL, -- Full structure of proposed changes (items, address, notes, etc.)
    reason TEXT,
    rejection_reason TEXT,
    old_total_amount NUMERIC(12,2) NOT NULL,  -- Use NUMERIC for exact money
    new_total_amount NUMERIC(12,2) NOT NULL,
    amount_difference NUMERIC(12,2) NOT NULL, -- new - old; positive = pay more, negative = refund
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT (NOW() + INTERVAL '48 hours'),
    responded_at TIMESTAMP WITH TIME ZONE  -- No comma here!
);

-- Partial unique index: only one pending proposal per order
CREATE UNIQUE INDEX IF NOT EXISTS unique_pending_proposal_per_order
    ON order_edit_proposals(order_id)
    WHERE status = 'pending';

-- Regular indexes
CREATE INDEX IF NOT EXISTS idx_order_edit_proposals_order_id ON order_edit_proposals(order_id);
CREATE INDEX IF NOT EXISTS idx_order_edit_proposals_store_id ON order_edit_proposals(store_id);
CREATE INDEX IF NOT EXISTS idx_order_edit_proposals_status ON order_edit_proposals(status);
CREATE INDEX IF NOT EXISTS idx_order_edit_proposals_expires_at 
    ON order_edit_proposals(expires_at) 
    WHERE status = 'pending';  -- For expiry cleanup queries
CREATE INDEX IF NOT EXISTS idx_order_edit_proposals_created_at 
    ON order_edit_proposals(created_at DESC);

-- ============================================================================
-- 2. Detailed item changes table
-- ============================================================================
CREATE TABLE IF NOT EXISTS order_edit_proposal_items (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    proposal_id UUID NOT NULL REFERENCES order_edit_proposals(id) ON DELETE CASCADE,
    change_type VARCHAR(20) NOT NULL CHECK (change_type IN ('added', 'removed', 'modified')),
    product_id INT NOT NULL REFERENCES products(id) ON DELETE RESTRICT,
    product_name TEXT NOT NULL,
    old_quantity INT,               -- NULL for 'added'
    new_quantity INT,               -- NULL for 'removed'
    old_price NUMERIC(12,2),        -- NULL for 'added'; use NUMERIC for money
    new_price NUMERIC(12,2),        -- NULL for 'removed'
    old_line_total NUMERIC(12,2),   -- NULL for 'added'
    new_line_total NUMERIC(12,2),   -- NULL for 'removed'
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()  -- No comma here!
);

-- Indexes for item table
CREATE INDEX IF NOT EXISTS idx_order_edit_proposal_items_proposal_id 
    ON order_edit_proposal_items(proposal_id);
CREATE INDEX IF NOT EXISTS idx_order_edit_proposal_items_product_id 
    ON order_edit_proposal_items(product_id);

-- ============================================================================
-- Comments for documentation
-- ============================================================================
COMMENT ON TABLE order_edit_proposals IS 'Stores proposed changes to orders that require user approval';
COMMENT ON TABLE order_edit_proposal_items IS 'Detailed line item changes for each order edit proposal';
COMMENT ON COLUMN order_edit_proposals.proposed_changes IS 'JSONB containing full change structure including items, address, notes, etc.';
COMMENT ON COLUMN order_edit_proposals.amount_difference IS 'Positive for additional payment needed, negative for refund';
COMMENT ON INDEX unique_pending_proposal_per_order IS 'Ensures only one pending proposal exists per order';