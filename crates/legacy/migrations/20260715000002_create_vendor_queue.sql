-- Create vendor_queue table for storing the prioritized queue of vendors
-- Each routing session has multiple vendor queue entries (one per vendor to try)

CREATE TABLE IF NOT EXISTS vendor_queue (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    
    -- Links to session
    routing_session_id UUID NOT NULL REFERENCES routing_sessions(id) ON DELETE CASCADE,
    
    -- Vendor info
    store_id UUID NOT NULL REFERENCES stores(id),
    position INT NOT NULL, -- 0-indexed position in queue
    
    -- Vendor status for this session
    status VARCHAR(50) NOT NULL DEFAULT 'PENDING',
    -- Status values: PENDING, RINGING, REVIEWING, REJECTED, ACCEPTED, TIMEOUT, SKIPPED
    
    -- Sorting criteria (for debugging/transparency)
    rating_score DECIMAL(3,2), -- e.g., 4.75
    distance_km DECIMAL(10,2), -- Distance from customer
    response_rate DECIMAL(5,2), -- e.g., 95.50 for 95.5%
    
    -- Timing
    ring_started_at TIMESTAMP,
    ring_ended_at TIMESTAMP,
    timeout_job_id VARCHAR(255), -- Redis job ID for cleanup
    
    -- Timestamps
    created_at TIMESTAMP NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP NOT NULL DEFAULT NOW(),
    
    -- Constraints
    CONSTRAINT vendor_queue_status_check 
        CHECK (status IN ('PENDING', 'RINGING', 'REVIEWING', 'REJECTED', 'ACCEPTED', 'TIMEOUT', 'SKIPPED')),
    CONSTRAINT vendor_queue_unique_position 
        UNIQUE (routing_session_id, position),
    CONSTRAINT vendor_queue_unique_store 
        UNIQUE (routing_session_id, store_id)
);

-- Indexes for performance
CREATE INDEX idx_vendor_queue_session_id ON vendor_queue(routing_session_id);
CREATE INDEX idx_vendor_queue_position ON vendor_queue(routing_session_id, position);
CREATE INDEX idx_vendor_queue_status ON vendor_queue(status);
CREATE INDEX idx_vendor_queue_store_id ON vendor_queue(store_id);

-- Add comment
COMMENT ON TABLE vendor_queue IS 'Stores prioritized queue of vendors for each routing session';
