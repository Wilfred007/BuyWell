-- Recovery migration: add columns that were missing in production despite earlier migrations.
-- All statements are idempotent (IF NOT EXISTS / DO EXCEPTION blocks).

-- Fix 1: store_team_members.invitation_token (from 20250623234649)
ALTER TABLE store_team_members
    ADD COLUMN IF NOT EXISTS invitation_token VARCHAR(255),
    ADD COLUMN IF NOT EXISTS invitation_expires_at TIMESTAMP WITH TIME ZONE;

DO $$ BEGIN
    ALTER TABLE store_team_members ADD CONSTRAINT store_team_members_invitation_token_key UNIQUE (invitation_token);
EXCEPTION WHEN duplicate_object THEN NULL;
END $$;

CREATE INDEX IF NOT EXISTS idx_store_team_members_invitation_token
    ON store_team_members(invitation_token) WHERE invitation_token IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_store_team_members_invitation_expires
    ON store_team_members(invitation_expires_at) WHERE invitation_expires_at IS NOT NULL;

-- Fix 2: group_conversations table and group_conversation_id columns (from 20260331215744)
CREATE TABLE IF NOT EXISTS group_conversations (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    contact_group_id UUID NOT NULL REFERENCES contact_groups(id) ON DELETE CASCADE,
    room_name VARCHAR(255),
    last_message_at TIMESTAMP WITH TIME ZONE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    UNIQUE(contact_group_id)
);

-- Add group_conversation_id to messages
ALTER TABLE messages
    ADD COLUMN IF NOT EXISTS group_conversation_id UUID REFERENCES group_conversations(id) ON DELETE CASCADE;

-- Allow conversation_id to be NULL so group-only messages can exist
DO $$ BEGIN
    ALTER TABLE messages ALTER COLUMN conversation_id DROP NOT NULL;
EXCEPTION WHEN others THEN NULL;
END $$;

CREATE INDEX IF NOT EXISTS idx_messages_group_conversation ON messages(group_conversation_id);

-- Add group_conversation_id to conversation_encryption_keys
ALTER TABLE conversation_encryption_keys
    ADD COLUMN IF NOT EXISTS group_conversation_id UUID REFERENCES group_conversations(id) ON DELETE CASCADE;

DO $$ BEGIN
    ALTER TABLE conversation_encryption_keys ALTER COLUMN conversation_id DROP NOT NULL;
EXCEPTION WHEN others THEN NULL;
END $$;

-- group_conversation_member_keys table
CREATE TABLE IF NOT EXISTS group_conversation_member_keys (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    group_conversation_id UUID NOT NULL REFERENCES group_conversations(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    encrypted_key TEXT NOT NULL,
    key_version INTEGER DEFAULT 1,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    UNIQUE(group_conversation_id, user_id, key_version)
);
