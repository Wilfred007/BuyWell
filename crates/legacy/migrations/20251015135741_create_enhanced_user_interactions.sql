-- Enhanced user interactions with store-level tracking
CREATE TABLE user_store_interactions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    interaction_type VARCHAR(30) NOT NULL CHECK (interaction_type IN (
        'store_view', 'store_search', 'product_view', 'product_search', 
        'cart_add', 'purchase', 'call_initiated', 'store_rated', 'store_followed'
    )),
    interaction_count INTEGER DEFAULT 1,
    interaction_value DECIMAL(10,2), -- Purchase amount, rating value, etc.
    session_id VARCHAR(255), -- Track session-based interactions
    user_location POINT, -- User's location during interaction
    last_interaction TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    UNIQUE(user_id, store_id, interaction_type, session_id)
);

-- Store performance metrics for automatic keyword assignment
CREATE TABLE store_performance_metrics (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    metric_date DATE NOT NULL DEFAULT CURRENT_DATE,
    
    -- Interaction metrics
    total_views INTEGER DEFAULT 0,
    unique_viewers INTEGER DEFAULT 0,
    total_searches INTEGER DEFAULT 0,
    conversion_rate DECIMAL(5,4) DEFAULT 0, -- purchases/views
    
    -- Performance metrics
    avg_response_time_hours DECIMAL(8,2),
    total_orders INTEGER DEFAULT 0,
    total_revenue DECIMAL(12,2) DEFAULT 0,
    avg_order_value DECIMAL(10,2) DEFAULT 0,
    
    -- Quality metrics
    avg_rating DECIMAL(3,2),
    total_ratings INTEGER DEFAULT 0,
    return_customer_rate DECIMAL(5,4) DEFAULT 0,
    
    -- Trending metrics
    view_growth_rate DECIMAL(5,4) DEFAULT 0, -- Compared to previous period
    order_growth_rate DECIMAL(5,4) DEFAULT 0,
    
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    UNIQUE(store_id, metric_date)
);

-- Keyword performance tracking
CREATE TABLE keyword_performance (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    keyword_id INTEGER NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    
    -- Performance since assignment
    views_since_assignment INTEGER DEFAULT 0,
    conversions_since_assignment INTEGER DEFAULT 0,
    revenue_since_assignment DECIMAL(12,2) DEFAULT 0,
    
    -- Performance metrics
    keyword_conversion_rate DECIMAL(5,4) DEFAULT 0,
    keyword_effectiveness_score DECIMAL(5,4) DEFAULT 0, -- 0-1 scale
    
    assignment_date TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    last_performance_check TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    UNIQUE(store_id, keyword_id)
);

-- Indexes for performance
CREATE INDEX IF NOT EXISTS idx_user_store_interactions_user_id ON user_store_interactions(user_id);
CREATE INDEX IF NOT EXISTS idx_user_store_interactions_store_id ON user_store_interactions(store_id);
CREATE INDEX IF NOT EXISTS idx_user_store_interactions_type ON user_store_interactions(interaction_type);
CREATE INDEX IF NOT EXISTS idx_user_store_interactions_session ON user_store_interactions(session_id);
CREATE INDEX IF NOT EXISTS idx_user_store_interactions_date ON user_store_interactions(last_interaction);

CREATE INDEX IF NOT EXISTS idx_store_performance_store_id ON store_performance_metrics(store_id);
CREATE INDEX IF NOT EXISTS idx_store_performance_date ON store_performance_metrics(metric_date);

CREATE INDEX IF NOT EXISTS idx_keyword_performance_store_id ON keyword_performance(store_id);
CREATE INDEX IF NOT EXISTS idx_keyword_performance_keyword_id ON keyword_performance(keyword_id);
CREATE INDEX IF NOT EXISTS idx_keyword_performance_score ON keyword_performance(keyword_effectiveness_score);