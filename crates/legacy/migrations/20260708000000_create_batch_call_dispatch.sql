-- Add batch call dispatch support for sequential vendor ringing
-- Migration: 20260708000000_create_batch_call_dispatch

-- Step 1: Make questionnaire fields nullable (can be filled after call starts)
ALTER TABLE calls 
ALTER COLUMN urgency_level DROP NOT NULL,
ALTER COLUMN is_one_time DROP NOT NULL,
ALTER COLUMN frequency_type DROP NOT NULL;

-- Step 2: Add batch_call_id to link all vendor attempts in a batch
ALTER TABLE calls 
ADD COLUMN IF NOT EXISTS batch_call_id VARCHAR(255);

CREATE INDEX IF NOT EXISTS idx_calls_batch_call_id ON calls(batch_call_id);

-- Step 3: Create dispatch log table for tracking sequential ringing attempts
CREATE TABLE IF NOT EXISTS call_dispatch_log (
    id SERIAL PRIMARY KEY,
    channel_id VARCHAR(255) NOT NULL,
    batch_call_id VARCHAR(255) NOT NULL,
    candidate_id UUID NOT NULL REFERENCES users(id),
    candidate_store_id UUID REFERENCES stores(id),
    status VARCHAR(50) NOT NULL CHECK (status IN (
        'pending', 'ringing', 'reviewing', 'accepted', 
        'declined', 'timed_out', 'unavailable', 'cancelled'
    )),
    reason TEXT,
    started_at TIMESTAMP,
    ended_at TIMESTAMP,
    created_at TIMESTAMP DEFAULT NOW(),
    updated_at TIMESTAMP DEFAULT NOW()
);

-- Step 4: Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_dispatch_log_channel_id ON call_dispatch_log(channel_id);
CREATE INDEX IF NOT EXISTS idx_dispatch_log_batch_call_id ON call_dispatch_log(batch_call_id);
CREATE INDEX IF NOT EXISTS idx_dispatch_log_candidate_id ON call_dispatch_log(candidate_id);
CREATE INDEX IF NOT EXISTS idx_dispatch_log_status ON call_dispatch_log(status);

-- Step 5: Add trigger to update updated_at timestamp
CREATE OR REPLACE FUNCTION update_dispatch_log_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER dispatch_log_updated_at_trigger
    BEFORE UPDATE ON call_dispatch_log
    FOR EACH ROW
    EXECUTE FUNCTION update_dispatch_log_updated_at();

-- Step 6: Add comments for documentation
COMMENT ON TABLE call_dispatch_log IS 'Tracks sequential vendor ringing attempts for batch/keyword calls';
COMMENT ON COLUMN call_dispatch_log.batch_call_id IS 'Links all vendor attempts for a single caller request';
COMMENT ON COLUMN call_dispatch_log.status IS 'Current state: pending, ringing, reviewing, accepted, declined, timed_out, unavailable, cancelled';
COMMENT ON COLUMN call_dispatch_log.started_at IS 'When this vendor attempt began (null if not started yet)';
COMMENT ON COLUMN call_dispatch_log.ended_at IS 'When this vendor attempt concluded';

COMMENT ON COLUMN calls.batch_call_id IS 'Links this call to a batch dispatch session (null for direct calls)';
