-- Create conversation_participants table for flexible group membership

CREATE TABLE IF NOT EXISTS conversation_participants (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role VARCHAR(10) NOT NULL DEFAULT 'member', -- 'owner' | 'member'
    joined_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    left_at TIMESTAMPTZ NULL, -- For future "leave group" feature
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    
    CONSTRAINT conversation_participants_unique UNIQUE(conversation_id, user_id),
    CONSTRAINT conversation_participants_role_check CHECK (role IN ('owner', 'member'))
);

-- Indexes for efficient queries
CREATE INDEX IF NOT EXISTS idx_conv_participants_conv ON conversation_participants(conversation_id);
CREATE INDEX IF NOT EXISTS idx_conv_participants_user ON conversation_participants(user_id);
CREATE INDEX IF NOT EXISTS idx_conv_participants_active ON conversation_participants(conversation_id, user_id) 
WHERE left_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_conv_participants_role ON conversation_participants(conversation_id, role)
WHERE left_at IS NULL;

-- Trigger for updated_at
CREATE OR REPLACE FUNCTION update_conversation_participants_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trigger_update_conversation_participants_updated_at
    BEFORE UPDATE ON conversation_participants
    FOR EACH ROW
    EXECUTE FUNCTION update_conversation_participants_updated_at();

-- Comments
COMMENT ON TABLE conversation_participants IS 'Tracks membership in group conversations. left_at enables future leave/remove features.';
COMMENT ON COLUMN conversation_participants.role IS 'owner = creator, member = regular participant';
COMMENT ON COLUMN conversation_participants.left_at IS 'NULL = active member, non-NULL = left or removed';
