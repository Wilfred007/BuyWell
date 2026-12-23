-- Add batch dispatch fields to routing_sessions and vendor_queue tables
-- This enables immutable snapshots, stable identifiers, and recovery

-- Add batch fields to routing_sessions
ALTER TABLE routing_sessions 
  ADD COLUMN IF NOT EXISTS batch_id UUID UNIQUE DEFAULT gen_random_uuid(),
  ADD COLUMN IF NOT EXISTS expires_at TIMESTAMPTZ,
  ADD COLUMN IF NOT EXISTS revision INTEGER DEFAULT 1,
  ADD COLUMN IF NOT EXISTS questionnaire_revision INTEGER DEFAULT 1,
  ADD COLUMN IF NOT EXISTS accepted_attempt_id UUID,
  ADD COLUMN IF NOT EXISTS terminal_reason VARCHAR(50),
  ADD COLUMN IF NOT EXISTS call_type VARCHAR(20);

-- Add indexes for batch operations
CREATE INDEX IF NOT EXISTS idx_routing_sessions_batch_id ON routing_sessions(batch_id);
CREATE INDEX IF NOT EXISTS idx_routing_sessions_expires_at ON routing_sessions(expires_at);

-- Add attempt fields to vendor_queue
ALTER TABLE vendor_queue 
  ADD COLUMN IF NOT EXISTS attempt_id UUID UNIQUE DEFAULT gen_random_uuid(),
  ADD COLUMN IF NOT EXISTS snapshot_name VARCHAR(255),
  ADD COLUMN IF NOT EXISTS snapshot_image_url TEXT,
  ADD COLUMN IF NOT EXISTS accepted_by_user_id UUID REFERENCES users(id),
  ADD COLUMN IF NOT EXISTS reason TEXT;

-- Add index for attempt_id lookups
CREATE INDEX IF NOT EXISTS idx_vendor_queue_attempt_id ON vendor_queue(attempt_id);
CREATE INDEX IF NOT EXISTS idx_vendor_queue_accepted_by ON vendor_queue(accepted_by_user_id);

-- Add terminal reason constraint
ALTER TABLE routing_sessions 
  ADD CONSTRAINT routing_sessions_terminal_reason_check 
    CHECK (terminal_reason IS NULL OR terminal_reason IN (
      'all_declined', 'all_timed_out', 'no_vendors_available', 'mixed', 'cancelled', 'accepted'
    ));

-- Add call_type constraint
ALTER TABLE routing_sessions 
  ADD CONSTRAINT routing_sessions_call_type_check 
    CHECK (call_type IS NULL OR call_type IN ('audio', 'video'));

-- Update status constraint to include PREVIEWED
ALTER TABLE routing_sessions 
  DROP CONSTRAINT IF EXISTS routing_sessions_status_check;

ALTER TABLE routing_sessions 
  ADD CONSTRAINT routing_sessions_status_check 
    CHECK (status IN ('PREVIEWED', 'RINGING', 'REVIEWING', 'CONNECTED', 'CANCELLED', 'FINISHED', 'EXHAUSTED'));

-- Add comments
COMMENT ON COLUMN routing_sessions.batch_id IS 'Unique identifier for the batch snapshot, returned to client';
COMMENT ON COLUMN routing_sessions.expires_at IS 'Snapshot expires 5 minutes after creation';
COMMENT ON COLUMN routing_sessions.revision IS 'Monotonic revision counter for event ordering';
COMMENT ON COLUMN routing_sessions.questionnaire_revision IS 'Tracks questionnaire updates during dispatch';
COMMENT ON COLUMN routing_sessions.accepted_attempt_id IS 'Which attempt was accepted (if any)';
COMMENT ON COLUMN routing_sessions.terminal_reason IS 'Deterministic failure reason when exhausted';

COMMENT ON COLUMN vendor_queue.attempt_id IS 'Unique stable identifier for this dispatch attempt';
COMMENT ON COLUMN vendor_queue.snapshot_name IS 'Store name at snapshot time';
COMMENT ON COLUMN vendor_queue.snapshot_image_url IS 'Store image URL at snapshot time';
COMMENT ON COLUMN vendor_queue.accepted_by_user_id IS 'Which team member accepted (if any)';
COMMENT ON COLUMN vendor_queue.reason IS 'Human-readable reason for terminal states';
