-- Create location sharing sessions table
CREATE TABLE IF NOT EXISTS location_sharing_sessions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id UUID REFERENCES conversations(id) ON DELETE SET NULL,
    sharer_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipient_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status VARCHAR(20) NOT NULL DEFAULT 'active', -- 'active', 'paused', 'ended'
    started_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    ended_at TIMESTAMP WITH TIME ZONE,
    expires_at TIMESTAMP WITH TIME ZONE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    -- Ensure sharer and recipient are different
    CHECK (sharer_id != recipient_id)
);

-- Create location updates table
CREATE TABLE IF NOT EXISTS location_updates (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    session_id UUID NOT NULL REFERENCES location_sharing_sessions(id) ON DELETE CASCADE,
    latitude DOUBLE PRECISION NOT NULL,
    longitude DOUBLE PRECISION NOT NULL,
    accuracy DOUBLE PRECISION, -- in meters
    heading DOUBLE PRECISION, -- in degrees (0-360)
    speed DOUBLE PRECISION, -- in m/s
    timestamp TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create indexes for location_sharing_sessions
CREATE INDEX IF NOT EXISTS idx_location_sessions_sharer ON location_sharing_sessions(sharer_id);
CREATE INDEX IF NOT EXISTS idx_location_sessions_recipient ON location_sharing_sessions(recipient_id);
CREATE INDEX IF NOT EXISTS idx_location_sessions_status ON location_sharing_sessions(status) WHERE status = 'active';
CREATE INDEX IF NOT EXISTS idx_location_sessions_conversation ON location_sharing_sessions(conversation_id) WHERE conversation_id IS NOT NULL;

-- Create indexes for location_updates
CREATE INDEX IF NOT EXISTS idx_location_updates_session ON location_updates(session_id);
CREATE INDEX IF NOT EXISTS idx_location_updates_timestamp ON location_updates(session_id, timestamp DESC);

-- Add comments for documentation
COMMENT ON TABLE location_sharing_sessions IS 'Tracks active location sharing sessions between users';
COMMENT ON COLUMN location_sharing_sessions.status IS 'Session status: active, paused, or ended';
COMMENT ON COLUMN location_sharing_sessions.expires_at IS 'Optional expiration time for the sharing session';
COMMENT ON TABLE location_updates IS 'Stores location updates for sharing sessions';
COMMENT ON COLUMN location_updates.accuracy IS 'GPS accuracy in meters';
COMMENT ON COLUMN location_updates.heading IS 'Direction of travel in degrees (0-360)';
COMMENT ON COLUMN location_updates.speed IS 'Speed of travel in meters per second';
