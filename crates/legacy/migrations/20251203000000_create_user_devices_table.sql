-- Create user_devices table for storing device tokens (VoIP and FCM)
CREATE TABLE IF NOT EXISTS user_devices (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    voip_token TEXT,
    fcm_token TEXT,
    platform TEXT NOT NULL DEFAULT 'unknown', -- 'ios', 'android', 'unknown'
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(user_id)
);

-- Create indexes for fast lookups
CREATE INDEX IF NOT EXISTS idx_user_devices_user_id ON user_devices(user_id);
CREATE INDEX IF NOT EXISTS idx_user_devices_voip_token ON user_devices(voip_token) WHERE voip_token IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_user_devices_fcm_token ON user_devices(fcm_token) WHERE fcm_token IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_user_devices_platform ON user_devices(platform);

-- Add constraint to ensure platform is one of the valid values
ALTER TABLE user_devices 
ADD CONSTRAINT check_platform 
CHECK (platform IN ('ios', 'android', 'unknown'));

