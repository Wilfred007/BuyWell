-- Create keywords system tables
-- This is separate from the existing labels system

-- Main keywords table
CREATE TABLE keywords (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name VARCHAR(100) NOT NULL UNIQUE,
    description TEXT,
    image_url TEXT,
    icon VARCHAR(10), -- emoji or icon identifier
    category VARCHAR(50) NOT NULL DEFAULT 'general',
    is_active BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Many-to-many relationship between keywords and stores
CREATE TABLE keyword_stores (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    keyword_id UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    relevance_score DECIMAL(3,2) NOT NULL DEFAULT 0.0 CHECK (relevance_score >= 0.0 AND relevance_score <= 1.0),
    assignment_type VARCHAR(20) NOT NULL DEFAULT 'automatic', -- 'automatic' or 'manual'
    assigned_by UUID REFERENCES admins(id), -- null for automatic assignments
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(keyword_id, store_id)
);

-- Many-to-many relationship between keywords and products
CREATE TABLE keyword_products (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    keyword_id UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    relevance_score DECIMAL(3,2) NOT NULL DEFAULT 0.0 CHECK (relevance_score >= 0.0 AND relevance_score <= 1.0),
    assignment_type VARCHAR(20) NOT NULL DEFAULT 'automatic', -- 'automatic' or 'manual'
    assigned_by UUID REFERENCES admins(id), -- null for automatic assignments
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(keyword_id, product_id)
);

-- Analytics table for tracking keyword performance
CREATE TABLE keyword_analytics (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    keyword_id UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    date DATE NOT NULL DEFAULT CURRENT_DATE,
    view_count INTEGER NOT NULL DEFAULT 0,
    click_count INTEGER NOT NULL DEFAULT 0,
    search_count INTEGER NOT NULL DEFAULT 0,
    conversion_count INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(keyword_id, date)
);

-- Create indexes for better performance
CREATE INDEX IF NOT EXISTS idx_keywords_category ON keywords(category);
CREATE INDEX IF NOT EXISTS idx_keywords_name ON keywords(name);
CREATE INDEX IF NOT EXISTS idx_keywords_active ON keywords(is_active);

CREATE INDEX IF NOT EXISTS idx_keyword_stores_keyword_id ON keyword_stores(keyword_id);
CREATE INDEX IF NOT EXISTS idx_keyword_stores_store_id ON keyword_stores(store_id);
CREATE INDEX IF NOT EXISTS idx_keyword_stores_relevance ON keyword_stores(relevance_score DESC);
CREATE INDEX IF NOT EXISTS idx_keyword_stores_assignment_type ON keyword_stores(assignment_type);

CREATE INDEX IF NOT EXISTS idx_keyword_products_keyword_id ON keyword_products(keyword_id);
CREATE INDEX IF NOT EXISTS idx_keyword_products_product_id ON keyword_products(product_id);
CREATE INDEX IF NOT EXISTS idx_keyword_products_relevance ON keyword_products(relevance_score DESC);

CREATE INDEX IF NOT EXISTS idx_keyword_analytics_keyword_id ON keyword_analytics(keyword_id);
CREATE INDEX IF NOT EXISTS idx_keyword_analytics_date ON keyword_analytics(date DESC);

-- Create updated_at trigger function if it doesn't exist
CREATE OR REPLACE FUNCTION update_updated_at_column()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ language 'plpgsql';

-- Add triggers for updated_at
CREATE TRIGGER update_keywords_updated_at BEFORE UPDATE ON keywords
    FOR EACH ROW EXECUTE FUNCTION update_updated_at_column();

CREATE TRIGGER update_keyword_stores_updated_at BEFORE UPDATE ON keyword_stores
    FOR EACH ROW EXECUTE FUNCTION update_updated_at_column();

CREATE TRIGGER update_keyword_products_updated_at BEFORE UPDATE ON keyword_products
    FOR EACH ROW EXECUTE FUNCTION update_updated_at_column();

CREATE TRIGGER update_keyword_analytics_updated_at BEFORE UPDATE ON keyword_analytics
    FOR EACH ROW EXECUTE FUNCTION update_updated_at_column();

-- Insert some sample keywords for testing
INSERT INTO keywords (name, description, category, icon) VALUES
('electrician', 'Professional electrical services and electrical products', 'service', '🔌'),
('plumber', 'Plumbing services and water-related repairs', 'service', '🔧'),
('restaurant', 'Food and dining establishments', 'food', '🍽️'),
('pharmacy', 'Medical supplies and pharmaceutical products', 'health', '💊'),
('grocery', 'Food items and household essentials', 'food', '🛒'),
('electronics', 'Electronic devices and gadgets', 'retail', '📱'),
('fashion', 'Clothing and fashion accessories', 'retail', '👗'),
('automotive', 'Car services and automotive parts', 'service', '🚗'),
('beauty', 'Beauty products and cosmetic services', 'beauty', '💄'),
('fitness', 'Gym equipment and fitness services', 'health', '💪');-- Add migration script here
