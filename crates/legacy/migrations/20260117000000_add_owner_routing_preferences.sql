-- Migration to add owner routing preferences table
-- This table stores whether the owner should be included in call routing for each intent type

CREATE TABLE IF NOT EXISTS call_routing_owner_preferences (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    intent_type call_intent_type NOT NULL,
    owner_included BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    UNIQUE(store_id, intent_type)
);

-- Create indexes for efficient queries
CREATE INDEX IF NOT EXISTS idx_call_routing_owner_preferences_store_id ON call_routing_owner_preferences(store_id);
CREATE INDEX IF NOT EXISTS idx_call_routing_owner_preferences_intent_type ON call_routing_owner_preferences(intent_type);
CREATE INDEX IF NOT EXISTS idx_call_routing_owner_preferences_store_intent ON call_routing_owner_preferences(store_id, intent_type);

-- Create trigger for updated_at
CREATE TRIGGER trigger_call_routing_owner_preferences_updated_at
    BEFORE UPDATE ON call_routing_owner_preferences
    FOR EACH ROW
    EXECUTE FUNCTION update_stores_updated_at();

-- Add comments for documentation
COMMENT ON TABLE call_routing_owner_preferences IS 'Stores whether the store owner should be included in call routing for each intent type';
COMMENT ON COLUMN call_routing_owner_preferences.store_id IS 'The store this preference applies to';
COMMENT ON COLUMN call_routing_owner_preferences.intent_type IS 'The call intent type (browsing_inquiry, ready_to_buy, enquiry)';
COMMENT ON COLUMN call_routing_owner_preferences.owner_included IS 'Whether the owner should be included in routing for this intent type (default: true)';
