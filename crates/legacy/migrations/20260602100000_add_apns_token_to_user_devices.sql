-- Add apns_token column to user_devices table for regular APNs pushes
-- This is separate from voip_token which is only for VoIP call notifications

ALTER TABLE user_devices 
ADD COLUMN IF NOT EXISTS apns_token TEXT;

-- Create index for fast lookups
CREATE INDEX IF NOT EXISTS idx_user_devices_apns_token 
ON user_devices(apns_token) 
WHERE apns_token IS NOT NULL;

-- Add comment to clarify token usage
COMMENT ON COLUMN user_devices.voip_token IS 'VoIP push token (PushKit) - ONLY for incoming call notifications';
COMMENT ON COLUMN user_devices.apns_token IS 'Regular APNs token - for normal notifications, badges, and silent background data pushes';
COMMENT ON COLUMN user_devices.fcm_token IS 'Firebase Cloud Messaging token for Android devices';
