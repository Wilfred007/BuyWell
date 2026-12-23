-- Add migration script here
-- Conversation Consolidation: Support single active conversation per user-store pair
-- This migration adds tracking for conversation source and prevents duplicate active conversations

-- Step 1: Add new columns to conversations table
ALTER TABLE conversations
ADD COLUMN IF NOT EXISTS initial_source VARCHAR(50) DEFAULT 'store_direct',
ADD COLUMN IF NOT EXISTS source_metadata JSONB DEFAULT '{}',
ADD COLUMN IF NOT EXISTS last_activity_at TIMESTAMP WITH TIME ZONE DEFAULT NOW();

-- Step 2: Create enum type for conversation sources
DO $$ BEGIN
    CREATE TYPE conversation_source AS ENUM (
        'store_direct',
        'keyword',
        'product',
        'category',
        'profile'
    );
EXCEPTION
    WHEN duplicate_object THEN null;
END $$;

-- Step 3: Backfill existing conversations with default values
UPDATE conversations
SET initial_source = 'store_direct',
    last_activity_at = COALESCE(last_message_at, updated_at, created_at)
WHERE initial_source IS NULL;

-- Step 4: Create index for fast lookup of active conversations
-- This ensures we can quickly find if a user has an active conversation with a store
-- We join with chat_assignments to check status
CREATE INDEX IF NOT EXISTS idx_conversations_user_store_lookup
ON conversations(participant1_id, store_id)
WHERE store_id IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_conversations_user_store_lookup_reverse
ON conversations(participant2_id, store_id)
WHERE store_id IS NOT NULL;

-- Step 5: Create function to check for active conversation
-- This will be used by application code to find existing active conversations
CREATE OR REPLACE FUNCTION get_active_conversation_for_user_store(
    p_user_id UUID,
    p_store_id UUID
)
RETURNS UUID AS $$
DECLARE
    v_conversation_id UUID;
BEGIN
    -- Find conversation where user is participant and has active assignment
    SELECT c.id INTO v_conversation_id
    FROM conversations c
    INNER JOIN chat_assignments ca ON ca.conversation_id = c.id
    WHERE c.store_id = p_store_id
      AND (c.participant1_id = p_user_id OR c.participant2_id = p_user_id)
      AND ca.status = 'active'
    ORDER BY ca.assigned_at DESC
    LIMIT 1;

    RETURN v_conversation_id;
END;
$$ LANGUAGE plpgsql;

-- Step 6: Add index for last_activity_at to support auto-resolution queries
CREATE INDEX IF NOT EXISTS idx_conversations_last_activity
ON conversations(last_activity_at)
WHERE last_activity_at IS NOT NULL;

-- Step 7: Add index on source_metadata for analytics queries
CREATE INDEX IF NOT EXISTS idx_conversations_source_metadata
ON conversations USING GIN (source_metadata)
WHERE source_metadata IS NOT NULL AND source_metadata != '{}'::jsonb;

-- Step 8: Add index on initial_source for analytics
CREATE INDEX IF NOT EXISTS idx_conversations_initial_source
ON conversations(initial_source)
WHERE initial_source IS NOT NULL;

-- Step 9: Create function to update last_activity_at on message insert
CREATE OR REPLACE FUNCTION update_conversation_activity()
RETURNS TRIGGER AS $$
BEGIN
    UPDATE conversations
    SET last_activity_at = NOW()
    WHERE id = NEW.conversation_id;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Step 10: Create trigger to automatically update last_activity_at
DROP TRIGGER IF EXISTS trigger_update_conversation_activity ON messages;
CREATE TRIGGER trigger_update_conversation_activity
    AFTER INSERT ON messages
    FOR EACH ROW
    EXECUTE FUNCTION update_conversation_activity();

-- Step 11: Create view for easy querying of active conversations
CREATE OR REPLACE VIEW active_conversations_with_source AS
SELECT
    c.id,
    c.participant1_id,
    c.participant2_id,
    c.store_id,
    c.initial_source,
    c.source_metadata,
    c.last_activity_at,
    c.created_at,
    ca.status,
    ca.assigned_to,
    ca.assigned_at
FROM conversations c
INNER JOIN chat_assignments ca ON ca.conversation_id = c.id
WHERE ca.status = 'active';

-- Step 12: Add comments for documentation
COMMENT ON COLUMN conversations.initial_source IS 'How the conversation was initiated: store_direct, keyword, product, category, profile';
COMMENT ON COLUMN conversations.source_metadata IS 'JSON metadata about the source (e.g., {"keyword_id": "...", "keyword_name": "...", "product_id": 123})';
COMMENT ON COLUMN conversations.last_activity_at IS 'Timestamp of last message in conversation, used for auto-resolution and activity tracking';
COMMENT ON FUNCTION get_active_conversation_for_user_store IS 'Returns conversation_id if user has active conversation with store, NULL otherwise';

-- Step 13: Grant necessary permissions (adjust as needed for your setup)
-- GRANT EXECUTE ON FUNCTION get_active_conversation_for_user_store TO your_app_user;
