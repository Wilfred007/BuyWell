-- Create routing_sessions table for sequential routing of keyword/category calls
-- This table tracks the overall routing session from start to finish

CREATE TABLE IF NOT EXISTS routing_sessions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    
    -- Customer info
    customer_id UUID NOT NULL REFERENCES users(id),
    
    -- Call details
    channel_id VARCHAR(255) NOT NULL UNIQUE,
    keyword_id UUID REFERENCES keywords(id),
    category_id INT, -- Optional: for future category-based routing
    
    -- Session state
    status VARCHAR(50) NOT NULL DEFAULT 'RINGING',
    -- Status values: RINGING, REVIEWING, CONNECTED, CANCELLED, FINISHED
    
    -- Current vendor being tried
    current_vendor_store_id UUID REFERENCES stores(id),
    current_vendor_position INT DEFAULT 0,
    
    -- Call request details (from questionnaire)
    intent_type call_intent_type NOT NULL,
    request_description TEXT NOT NULL,
    urgency_level call_urgency_level NOT NULL,
    is_one_time BOOLEAN NOT NULL,
    location_type call_location_type,
    frequency_type call_frequency_type NOT NULL,
    call_request_images TEXT[], -- Array of image URLs
    
    -- Timestamps
    created_at TIMESTAMP NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP NOT NULL DEFAULT NOW(),
    finished_at TIMESTAMP,
    
    -- Constraints
    CONSTRAINT routing_sessions_status_check 
        CHECK (status IN ('RINGING', 'REVIEWING', 'CONNECTED', 'CANCELLED', 'FINISHED'))
);

-- Indexes for performance
CREATE INDEX idx_routing_sessions_channel_id ON routing_sessions(channel_id);
CREATE INDEX idx_routing_sessions_status ON routing_sessions(status);
CREATE INDEX idx_routing_sessions_customer_id ON routing_sessions(customer_id);
CREATE INDEX idx_routing_sessions_created_at ON routing_sessions(created_at);

-- Add comment
COMMENT ON TABLE routing_sessions IS 'Tracks sequential routing sessions for keyword/category calls';
