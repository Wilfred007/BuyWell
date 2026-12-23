-- Enable multiple VoIP tokens per user for multi-device support
-- Changes primary key to support multiple devices per user

-- Add device_identifier column to uniquely identify each device
ALTER TABLE user_devices ADD COLUMN IF NOT EXISTS device_identifier TEXT;

-- Drop existing primary key constraint
ALTER TABLE user_devices DROP CONSTRAINT IF EXISTS user_devices_pkey;

-- Set device_identifier to voip_token for existing rows if NULL
UPDATE user_devices SET device_identifier = voip_token WHERE device_identifier IS NULL AND voip_token IS NOT NULL;

-- Create composite primary key that allows multiple devices per user
ALTER TABLE user_devices ADD PRIMARY KEY (user_id, device_identifier);

-- Add index for faster lookups when sending pushes to all user devices
CREATE INDEX IF NOT EXISTS idx_user_devices_user_id ON user_devices(user_id);

-- Add index for cleanup queries (finding stale tokens)
CREATE INDEX IF NOT EXISTS idx_user_devices_updated_at ON user_devices(updated_at);
