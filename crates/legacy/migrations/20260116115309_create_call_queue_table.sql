-- Migration to create call_queue table
-- This table stores queued calls when stores are busy and call waiting is enabled

CREATE TABLE IF NOT EXISTS call_queue (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    caller_id VARCHAR(255) NOT NULL,
    callee_id VARCHAR(255), -- Will be set when a team member becomes available
    intent_type call_intent_type,
    request_description TEXT,
    urgency_level call_urgency_level,
    is_one_time BOOLEAN,
    location_type call_location_type,
    frequency_type call_frequency_type,
    queue_position INTEGER NOT NULL,
    channel_id VARCHAR(255), -- Generated when call is being connected
    status VARCHAR(20) NOT NULL DEFAULT 'queued' CHECK (status IN ('queued', 'connecting', 'expired', 'cancelled', 'connected')),
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    expires_at TIMESTAMP WITH TIME ZONE NOT NULL,
    connected_at TIMESTAMP WITH TIME ZONE,
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW()
);

-- Create indexes for efficient queries
CREATE INDEX IF NOT EXISTS idx_call_queue_store_id ON call_queue(store_id);
CREATE INDEX IF NOT EXISTS idx_call_queue_status ON call_queue(status);
CREATE INDEX IF NOT EXISTS idx_call_queue_store_status ON call_queue(store_id, status);
CREATE INDEX IF NOT EXISTS idx_call_queue_expires_at ON call_queue(expires_at);
CREATE INDEX IF NOT EXISTS idx_call_queue_store_position ON call_queue(store_id, queue_position) WHERE status = 'queued';

-- Create trigger for updated_at
CREATE TRIGGER trigger_call_queue_updated_at
    BEFORE UPDATE ON call_queue
    FOR EACH ROW
    EXECUTE FUNCTION update_updated_at_column();

-- Add comments for documentation
COMMENT ON TABLE call_queue IS 'Stores queued calls when stores are busy and call waiting is enabled';
COMMENT ON COLUMN call_queue.store_id IS 'The store this queued call is for';
COMMENT ON COLUMN call_queue.caller_id IS 'The user who is waiting in queue';
COMMENT ON COLUMN call_queue.callee_id IS 'The team member/owner who will receive this call (set when available)';
COMMENT ON COLUMN call_queue.queue_position IS 'Position in queue (1-based, lower is better)';
COMMENT ON COLUMN call_queue.status IS 'Queue status: queued, connecting, expired, cancelled, connected';
COMMENT ON COLUMN call_queue.expires_at IS 'When this queued call expires and should be removed';
