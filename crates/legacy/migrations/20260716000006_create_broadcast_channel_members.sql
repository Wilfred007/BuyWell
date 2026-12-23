-- Create broadcast channel members table
-- Stores the member list for each channel (snapshot of name/image at add time)
CREATE TABLE broadcast_channel_members (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    channel_id UUID NOT NULL REFERENCES broadcast_channels(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id),
    name VARCHAR(100),
    profile_image_url TEXT,
    added_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    removed_at TIMESTAMPTZ NULL,
    UNIQUE (channel_id, user_id)
);

-- Index for fetching channel members
CREATE INDEX idx_broadcast_channel_members_channel ON broadcast_channel_members(channel_id, removed_at);
