-- Migration to add call routing settings table
-- This table stores routing rules that map intent types to team members for store calls

-- Create call routing settings table
CREATE TABLE IF NOT EXISTS call_routing_settings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    intent_type call_intent_type NOT NULL,
    team_member_id UUID NOT NULL REFERENCES store_team_members(id) ON DELETE CASCADE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    UNIQUE(store_id, intent_type, team_member_id)
);

-- Create indexes for efficient queries
CREATE INDEX IF NOT EXISTS idx_call_routing_settings_store_id ON call_routing_settings(store_id);
CREATE INDEX IF NOT EXISTS idx_call_routing_settings_intent_type ON call_routing_settings(intent_type);
CREATE INDEX IF NOT EXISTS idx_call_routing_settings_store_intent ON call_routing_settings(store_id, intent_type);
CREATE INDEX IF NOT EXISTS idx_call_routing_settings_team_member_id ON call_routing_settings(team_member_id);

-- Create trigger for updated_at
CREATE TRIGGER trigger_call_routing_settings_updated_at
    BEFORE UPDATE ON call_routing_settings
    FOR EACH ROW
    EXECUTE FUNCTION update_stores_updated_at();

-- Add comments for documentation
COMMENT ON TABLE call_routing_settings IS 'Stores routing rules that map call intent types to team members for store calls';
COMMENT ON COLUMN call_routing_settings.store_id IS 'The store this routing rule applies to';
COMMENT ON COLUMN call_routing_settings.intent_type IS 'The call intent type (browsing_inquiry, ready_to_buy, enquiry)';
COMMENT ON COLUMN call_routing_settings.team_member_id IS 'The team member who should receive calls with this intent type';
