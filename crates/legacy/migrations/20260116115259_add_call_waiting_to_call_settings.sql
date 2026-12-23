-- Migration to add call waiting settings to call_settings table
-- These settings control call queue behavior for stores

ALTER TABLE call_settings 
ADD COLUMN IF NOT EXISTS call_waiting_enabled BOOLEAN NOT NULL DEFAULT FALSE,
ADD COLUMN IF NOT EXISTS max_queue_size INTEGER NOT NULL DEFAULT 4,
ADD COLUMN IF NOT EXISTS queue_timeout_seconds INTEGER NOT NULL DEFAULT 120;

-- Add comments for documentation
COMMENT ON COLUMN call_settings.call_waiting_enabled IS 'Whether call waiting/queue is enabled. When enabled, calls to busy stores are queued instead of rejected.';
COMMENT ON COLUMN call_settings.max_queue_size IS 'Maximum number of calls that can be in the queue (default: 4)';
COMMENT ON COLUMN call_settings.queue_timeout_seconds IS 'Maximum time a call can wait in queue before expiring (default: 120 seconds)';
