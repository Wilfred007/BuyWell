-- Enhance services table for detailed pricing models

-- 1. Update pricing_type constraint to include 'range'
ALTER TABLE services DROP CONSTRAINT IF EXISTS services_pricing_type_check;
ALTER TABLE services ADD CONSTRAINT services_pricing_type_check CHECK (pricing_type IN ('hourly', 'fixed_price', 'range'));

-- 2. Add price columns back to services table for quick access
ALTER TABLE services ADD COLUMN IF NOT EXISTS min_price DECIMAL(12, 2) DEFAULT 0;
ALTER TABLE services ADD COLUMN IF NOT EXISTS max_price DECIMAL(12, 2);
ALTER TABLE services ADD COLUMN IF NOT EXISTS base_price DECIMAL(12, 2) DEFAULT 0; -- Used for fixed and hourly

-- 3. Add a constraint to ensure min_price <= max_price when both exist
ALTER TABLE services ADD CONSTRAINT services_price_range_check 
CHECK (max_price IS NULL OR max_price >= min_price);

-- 4. Update existing records to have a base_price from their first package if applicable
UPDATE services s
SET base_price = (
    SELECT package_price 
    FROM service_packages sp 
    WHERE sp.service_id = s.id 
    ORDER BY sp.id ASC 
    LIMIT 1
)
WHERE s.base_price = 0;

-- 5. Create instant service messages table (for chat offers)
CREATE TABLE IF NOT EXISTS instant_service_messages (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    message_id UUID NOT NULL REFERENCES messages(id) ON DELETE CASCADE UNIQUE,
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,

    -- Service details snapshot
    service_name VARCHAR(255) NOT NULL,
    description TEXT,
    pricing_type VARCHAR(20) NOT NULL,
    base_price DECIMAL(12, 2) DEFAULT 0,
    min_price DECIMAL(12, 2) DEFAULT 0,
    max_price DECIMAL(12, 2),
    service_image_id VARCHAR(255),
    category_name VARCHAR(255) DEFAULT 'instant service',

    -- Context
    source_context VARCHAR(20) NOT NULL CHECK (source_context IN ('call', 'chat')),
    call_id UUID REFERENCES calls(id) ON DELETE SET NULL,
    created_by_user_id UUID NOT NULL REFERENCES users(id),
    handled_by_team_member_id UUID REFERENCES store_team_members(id),

    -- Persistence
    saved_service_id INTEGER REFERENCES services(id),

    -- Status
    status VARCHAR(20) DEFAULT 'pending' CHECK (status IN ('pending', 'accepted', 'rejected', 'expired')),
    responded_at TIMESTAMPTZ,
    response_note TEXT,

    -- Conversion
    order_id UUID REFERENCES orders(id) ON DELETE SET NULL,
    conversion_value DECIMAL(12, 2),
    converted_at TIMESTAMPTZ,

    -- Expiration
    expires_at TIMESTAMPTZ DEFAULT (NOW() + INTERVAL '24 hours'),

    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

-- 6. Link instant services to complimentary groups
CREATE TABLE IF NOT EXISTS instant_service_complimentary_groups (
    id SERIAL PRIMARY KEY,
    instant_service_message_id UUID NOT NULL REFERENCES instant_service_messages(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    min_selections INTEGER NOT NULL DEFAULT 0,
    max_selections INTEGER NOT NULL DEFAULT 1,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

-- 7. Link instant services to extras groups
CREATE TABLE IF NOT EXISTS instant_service_extras_groups (
    id SERIAL PRIMARY KEY,
    instant_service_message_id UUID NOT NULL REFERENCES instant_service_messages(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

-- 8. Indexes for performance
CREATE INDEX IF NOT EXISTS idx_instant_service_messages_conversation_id ON instant_service_messages(conversation_id);
CREATE INDEX IF NOT EXISTS idx_instant_service_messages_store_id ON instant_service_messages(store_id);
CREATE INDEX IF NOT EXISTS idx_instant_service_messages_status ON instant_service_messages(status);
