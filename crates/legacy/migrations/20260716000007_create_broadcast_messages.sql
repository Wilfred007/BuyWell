-- Create broadcast messages table
-- Stores each broadcast action (the aggregate message sent to the channel)
CREATE TABLE broadcast_messages (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id UUID NOT NULL REFERENCES broadcast_channels(id) ON DELETE CASCADE,
    text TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Index for fetching channel's broadcast history
CREATE INDEX idx_broadcast_messages_channel ON broadcast_messages(channel_id, created_at DESC);
