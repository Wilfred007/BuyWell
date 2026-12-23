-- Order sharing: tracks which users have been granted access to view an
-- order (and at what level) beyond the buyer and seller, who always have
-- access implicitly.
CREATE TABLE IF NOT EXISTS shared_order_access (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    order_id UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    granted_by UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    access_level VARCHAR(20) NOT NULL CHECK (access_level IN ('view_only', 'updates_only', 'full_access')),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (order_id, user_id)
);

CREATE INDEX IF NOT EXISTS idx_shared_order_access_order_id ON shared_order_access(order_id);
CREATE INDEX IF NOT EXISTS idx_shared_order_access_user_id ON shared_order_access(user_id);
