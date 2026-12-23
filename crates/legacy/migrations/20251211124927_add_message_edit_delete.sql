-- Add edit and delete functionality to messages table

-- Add edit-related columns
ALTER TABLE messages
ADD COLUMN edited_at TIMESTAMP WITH TIME ZONE,
ADD COLUMN is_deleted BOOLEAN DEFAULT FALSE NOT NULL,
ADD COLUMN deleted_at TIMESTAMP WITH TIME ZONE;

-- Create indexes for edit/delete lookups
CREATE INDEX IF NOT EXISTS idx_messages_edited ON messages(edited_at) WHERE edited_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_messages_deleted ON messages(is_deleted) WHERE is_deleted = TRUE;
CREATE INDEX IF NOT EXISTS idx_messages_deleted_at ON messages(deleted_at) WHERE deleted_at IS NOT NULL;

-- Add comments for documentation
COMMENT ON COLUMN messages.edited_at IS 'Timestamp when the message was last edited';
COMMENT ON COLUMN messages.is_deleted IS 'Flag indicating if this message has been deleted (soft delete)';
COMMENT ON COLUMN messages.deleted_at IS 'Timestamp when the message was deleted';
