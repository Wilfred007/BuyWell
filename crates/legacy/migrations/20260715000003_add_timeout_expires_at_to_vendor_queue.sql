-- Add timeout expiration tracking for durable timeout jobs
-- This allows recovery of missed timeouts after server crashes

ALTER TABLE vendor_queue 
ADD COLUMN timeout_expires_at TIMESTAMPTZ;

-- Index for efficient timeout job recovery queries
CREATE INDEX idx_vendor_queue_timeout_recovery 
ON vendor_queue(timeout_expires_at) 
WHERE status IN ('RINGING', 'REVIEWING') AND timeout_expires_at IS NOT NULL;

-- Comment explaining the purpose
COMMENT ON COLUMN vendor_queue.timeout_expires_at IS 
'Timestamp when the vendor timeout should fire. Used for crash recovery and missed timeout detection.';
