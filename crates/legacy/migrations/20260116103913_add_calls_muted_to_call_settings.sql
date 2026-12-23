-- Migration to add calls_muted column to call_settings table
-- This allows users to mute all incoming calls, overriding all other call settings

ALTER TABLE call_settings 
ADD COLUMN IF NOT EXISTS calls_muted BOOLEAN NOT NULL DEFAULT FALSE;

-- Create index on calls_muted for faster filtering
CREATE INDEX IF NOT EXISTS idx_call_settings_calls_muted ON call_settings(calls_muted) WHERE calls_muted = TRUE;

-- Add comment for documentation
COMMENT ON COLUMN call_settings.calls_muted IS 'Whether the user has muted all incoming calls. When true, overrides all other call settings and prevents any calls from being received.';
