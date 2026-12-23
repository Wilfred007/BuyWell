-- Create group_conversations table
CREATE TABLE IF NOT EXISTS group_conversations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    contact_group_id UUID NOT NULL REFERENCES contact_groups(id) ON DELETE CASCADE,
    room_name VARCHAR(255), -- LiveKit room name
    last_message_at TIMESTAMP WITH TIME ZONE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    UNIQUE(contact_group_id)
);

-- Modify messages table to support both 1-on-1 and group conversations
ALTER TABLE messages ALTER COLUMN conversation_id DROP NOT NULL;
ALTER TABLE messages ADD COLUMN group_conversation_id UUID REFERENCES group_conversations(id) ON DELETE CASCADE;

-- Add check constraint to ensure message belongs to exactly one conversation type
ALTER TABLE messages ADD CONSTRAINT msg_conversation_check 
CHECK (
    (conversation_id IS NOT NULL AND group_conversation_id IS NULL) OR 
    (conversation_id IS NULL AND group_conversation_id IS NOT NULL)
);

-- Create index for group messages
CREATE INDEX IF NOT EXISTS idx_messages_group_conversation ON messages(group_conversation_id);

-- Create table for group encryption keys
-- For groups, we store the group's symmetric key encrypted for each member individually
CREATE TABLE IF NOT EXISTS group_conversation_member_keys (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_conversation_id UUID NOT NULL REFERENCES group_conversations(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    encrypted_key TEXT NOT NULL, -- The group's symmetric key encrypted with this user's public key
    key_version INTEGER DEFAULT 1,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    UNIQUE(group_conversation_id, user_id, key_version)
);

-- Trigger for group_conversations updated_at
CREATE OR REPLACE FUNCTION update_group_conversations_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trigger_update_group_conversations_updated_at
    BEFORE UPDATE ON group_conversations
    FOR EACH ROW
    EXECUTE FUNCTION update_group_conversations_updated_at();
