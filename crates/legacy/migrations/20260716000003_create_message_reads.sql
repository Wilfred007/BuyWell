-- Create message_reads table for per-user read receipts in group chats

CREATE TABLE IF NOT EXISTS message_reads (
    message_id UUID NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    read_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    
    PRIMARY KEY (message_id, user_id)
);

-- Indexes for efficient queries
CREATE INDEX IF NOT EXISTS idx_message_reads_message ON message_reads(message_id);
CREATE INDEX IF NOT EXISTS idx_message_reads_user ON message_reads(user_id);
CREATE INDEX IF NOT EXISTS idx_message_reads_timestamp ON message_reads(read_at DESC);

-- Composite index for efficient "read by all" queries
CREATE INDEX IF NOT EXISTS idx_message_reads_message_timestamp ON message_reads(message_id, read_at);

-- Comments
COMMENT ON TABLE message_reads IS 'Per-user read receipts for group messages. Single messages.read_at still used for 1:1 chats.';
COMMENT ON COLUMN message_reads.message_id IS 'Reference to the message that was read';
COMMENT ON COLUMN message_reads.user_id IS 'User who read the message';
COMMENT ON COLUMN message_reads.read_at IS 'Timestamp when the message was read';
