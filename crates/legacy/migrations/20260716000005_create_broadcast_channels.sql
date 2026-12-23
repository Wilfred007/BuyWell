-- Create broadcast channels table
-- Stores the channel definition (name, image, owner)
CREATE TABLE broadcast_channels (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_id UUID NOT NULL REFERENCES users(id),
    name VARCHAR(60) NOT NULL,
    description VARCHAR(100),
    image_url TEXT,
    store_id UUID REFERENCES stores(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    deleted_at TIMESTAMPTZ NULL
);

-- Index for fetching owner's channels
CREATE INDEX idx_broadcast_channels_owner ON broadcast_channels(owner_id, deleted_at, updated_at DESC);
