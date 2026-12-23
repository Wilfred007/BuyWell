-- Create instant product messages table
CREATE TABLE IF NOT EXISTS instant_product_messages (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    message_id UUID NOT NULL REFERENCES messages(id) ON DELETE CASCADE UNIQUE,
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,

    -- Product details
    product_name VARCHAR(255) NOT NULL,
    price DECIMAL(10, 2) NOT NULL,
    product_image_id VARCHAR(255), -- Cloudflare image ID
    category_name VARCHAR(255) DEFAULT 'instant product',

    -- Tracking tags (for analytics filtering)
    source_context VARCHAR(20) NOT NULL CHECK (source_context IN ('call', 'chat')),
    call_id UUID REFERENCES calls(id) ON DELETE SET NULL,
    created_by_user_id UUID NOT NULL REFERENCES users(id),
    handled_by_team_member_id UUID REFERENCES store_team_members(id),

    -- Persistence flag
    save_to_db BOOLEAN DEFAULT false,
    saved_product_id INTEGER REFERENCES products(id), -- If converted to permanent product

    -- Response tracking
    status VARCHAR(20) DEFAULT 'pending' CHECK (status IN ('pending', 'accepted', 'rejected', 'expired')),
    responded_at TIMESTAMPTZ,
    response_note TEXT,

    -- Conversion tracking (links to actual sale)
    order_id UUID REFERENCES orders(id) ON DELETE SET NULL,
    conversion_value DECIMAL(10, 2),
    converted_at TIMESTAMPTZ,

    -- Expiration
    expires_at TIMESTAMPTZ DEFAULT (NOW() + INTERVAL '24 hours'),

    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

-- Link instant products to complimentary groups (reuses existing groups/items)
CREATE TABLE IF NOT EXISTS instant_product_complimentary_groups (
    id SERIAL PRIMARY KEY,
    instant_product_message_id UUID NOT NULL REFERENCES instant_product_messages(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    min_selections INTEGER NOT NULL DEFAULT 0,
    max_selections INTEGER NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

-- Link instant products to extras groups (reuses existing groups/items)
CREATE TABLE IF NOT EXISTS instant_product_extras_groups (
    id SERIAL PRIMARY KEY,
    instant_product_message_id UUID NOT NULL REFERENCES instant_product_messages(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

-- Indexes for instant_product_messages
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_message_id ON instant_product_messages(message_id);
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_conversation_id ON instant_product_messages(conversation_id);
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_store_id ON instant_product_messages(store_id);
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_source_context ON instant_product_messages(source_context);
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_call_id ON instant_product_messages(call_id) WHERE call_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_created_by ON instant_product_messages(created_by_user_id);
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_team_member ON instant_product_messages(handled_by_team_member_id) WHERE handled_by_team_member_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_status ON instant_product_messages(status);
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_order ON instant_product_messages(order_id) WHERE order_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_store_created ON instant_product_messages(store_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_instant_product_messages_expires_at ON instant_product_messages(expires_at) WHERE status = 'pending';

-- Indexes for group relationships
CREATE INDEX IF NOT EXISTS idx_instant_product_complimentary_groups_instant_product ON instant_product_complimentary_groups(instant_product_message_id);
CREATE INDEX IF NOT EXISTS idx_instant_product_complimentary_groups_group ON instant_product_complimentary_groups(group_id);
CREATE INDEX IF NOT EXISTS idx_instant_product_extras_groups_instant_product ON instant_product_extras_groups(instant_product_message_id);
CREATE INDEX IF NOT EXISTS idx_instant_product_extras_groups_group ON instant_product_extras_groups(group_id);
