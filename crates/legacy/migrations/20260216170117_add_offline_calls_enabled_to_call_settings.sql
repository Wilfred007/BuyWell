-- Migration to add offline_calls_enabled setting to call_settings table
-- This setting allows users to receive PSTN calls when they are offline (no WebSocket connection)

ALTER TABLE call_settings 
ADD COLUMN IF NOT EXISTS offline_calls_enabled BOOLEAN NOT NULL DEFAULT FALSE;

-- Add comment for documentation
COMMENT ON COLUMN call_settings.offline_calls_enabled IS 'When enabled, allows callers to reach the user via PSTN/phone call even when the user is offline (no WebSocket connection). If disabled and user is offline, calls will be rejected with an offline message.';
