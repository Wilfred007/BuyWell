-- Add reply and forward functionality to messages table

-- Add reply-related columns
ALTER TABLE messages
ADD COLUMN reply_to_message_id UUID REFERENCES messages(id) ON DELETE SET NULL,
ADD COLUMN reply_preview_text TEXT,
ADD COLUMN reply_preview_type VARCHAR(20),
ADD COLUMN reply_sender_id UUID REFERENCES users(id) ON DELETE SET NULL,
ADD COLUMN reply_sender_name VARCHAR(255);

-- Add forward-related columns
ALTER TABLE messages
ADD COLUMN is_forwarded BOOLEAN DEFAULT FALSE NOT NULL,
ADD COLUMN original_message_id UUID REFERENCES messages(id) ON DELETE SET NULL;

-- Create indexes for reply lookups
CREATE INDEX IF NOT EXISTS idx_messages_reply_to ON messages(reply_to_message_id) WHERE reply_to_message_id IS NOT NULL;

-- Create index for forwarded messages
CREATE INDEX IF NOT EXISTS idx_messages_forwarded ON messages(is_forwarded) WHERE is_forwarded = TRUE;

-- Create index for original message tracking
CREATE INDEX IF NOT EXISTS idx_messages_original ON messages(original_message_id) WHERE original_message_id IS NOT NULL;

-- Add comment for documentation
COMMENT ON COLUMN messages.reply_to_message_id IS 'Reference to the message being replied to';
COMMENT ON COLUMN messages.reply_preview_text IS 'Cached preview text of the replied message (max 100 chars)';
COMMENT ON COLUMN messages.reply_preview_type IS 'Type of the replied message (text, image, audio, etc.)';
COMMENT ON COLUMN messages.reply_sender_id IS 'User ID of who sent the original message';
COMMENT ON COLUMN messages.reply_sender_name IS 'Name of who sent the original message (cached for performance)';
COMMENT ON COLUMN messages.is_forwarded IS 'Flag indicating if this message was forwarded from another conversation';
COMMENT ON COLUMN messages.original_message_id IS 'Reference to the original message if this is a forward';
