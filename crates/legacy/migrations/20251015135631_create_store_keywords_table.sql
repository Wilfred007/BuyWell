-- Create store_keywords table to link stores with keywords
CREATE TABLE store_keywords (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    keyword_id INTEGER NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    assignment_type VARCHAR(20) NOT NULL CHECK (assignment_type IN ('automatic', 'manual')),
    assigned_by UUID REFERENCES admins(id), -- NULL for automatic assignments
    assigned_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    is_active BOOLEAN DEFAULT TRUE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    -- Ensure unique store-keyword combinations
    UNIQUE(store_id, keyword_id)
);

-- Indexes for performance
CREATE INDEX IF NOT EXISTS idx_store_keywords_store_id ON store_keywords(store_id);
CREATE INDEX IF NOT EXISTS idx_store_keywords_keyword_id ON store_keywords(keyword_id);
CREATE INDEX IF NOT EXISTS idx_store_keywords_assignment_type ON store_keywords(assignment_type);
CREATE INDEX IF NOT EXISTS idx_store_keywords_active ON store_keywords(is_active);