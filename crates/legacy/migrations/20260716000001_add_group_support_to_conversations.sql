-- Add group conversation support to the conversations table

-- Add new columns for group conversations
ALTER TABLE conversations 
ADD COLUMN IF NOT EXISTS name VARCHAR(60),
ADD COLUMN IF NOT EXISTS description VARCHAR(100),
ADD COLUMN IF NOT EXISTS image_url TEXT;

-- Extend conversation_type to support 'group'
-- First, check and drop existing constraint
DO $$ 
BEGIN
    ALTER TABLE conversations DROP CONSTRAINT IF EXISTS conversations_type_check;
    ALTER TABLE conversations DROP CONSTRAINT IF EXISTS conversations_conversation_type_check;
EXCEPTION
    WHEN undefined_object THEN
        NULL;
END $$;

-- Add the new constraint supporting 'group' type
ALTER TABLE conversations 
ADD CONSTRAINT conversations_conversation_type_check 
CHECK (conversation_type IN ('user_to_user', 'user_to_vendor', 'group','store'));

-- For group conversations, participant1_id and participant2_id can be NULL
ALTER TABLE conversations 
ALTER COLUMN participant1_id DROP NOT NULL,
ALTER COLUMN participant2_id DROP NOT NULL;

-- Add constraint: if type is group, both participant IDs must be NULL
ALTER TABLE conversations 
ADD CONSTRAINT group_conv_no_participants_check
CHECK (
    (conversation_type != 'group') OR 
    (conversation_type = 'group' AND participant1_id IS NULL AND participant2_id IS NULL)
);

-- Add index for group conversations
CREATE INDEX IF NOT EXISTS idx_conversations_type_group ON conversations(conversation_type) 
WHERE conversation_type = 'group';

-- Add index for group name searches
CREATE INDEX IF NOT EXISTS idx_conversations_name ON conversations(name) 
WHERE name IS NOT NULL;

COMMENT ON COLUMN conversations.name IS 'Group name (NULL for 1:1 conversations)';
COMMENT ON COLUMN conversations.description IS 'Group description (NULL for 1:1 conversations)';
COMMENT ON COLUMN conversations.image_url IS 'Group image URL (NULL for 1:1 conversations)';
