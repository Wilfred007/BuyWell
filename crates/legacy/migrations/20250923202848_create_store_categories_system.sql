-- Create store categories table
CREATE TABLE IF NOT EXISTS store_categories (
    id SERIAL PRIMARY KEY,
    name VARCHAR(255) NOT NULL UNIQUE,
    description TEXT,
    icon VARCHAR(255),
    is_active BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Insert predefined store categories
INSERT INTO store_categories (name, description, icon) VALUES 
('Food & Restaurants', 'Restaurants, cafes, food delivery, catering services', 'restaurant'),
('Fashion & Clothing', 'Clothing stores, boutiques, fashion accessories', 'shirt'),
('Electronics & Tech', 'Electronics stores, gadgets, tech accessories', 'laptop'),
('Health & Beauty', 'Pharmacies, beauty salons, cosmetics, wellness centers', 'heart'),
('Home & Garden', 'Furniture, home decor, gardening supplies', 'home'),
('Sports & Fitness', 'Sports equipment, gyms, fitness centers', 'dumbbell'),
('Automotive', 'Car dealerships, auto repair, car accessories', 'car'),
('Education & Training', 'Schools, training centers, educational services', 'graduation-cap'),
('Entertainment', 'Event planning, entertainment venues, media services', 'music'),
('Professional Services', 'Legal, accounting, consulting, business services', 'briefcase'),
('Retail & Shopping', 'General retail stores, shopping centers', 'shopping-bag'),
('Travel & Tourism', 'Travel agencies, hotels, tour operators', 'plane'),
('Real Estate', 'Property sales, rentals, real estate services', 'building'),
('Financial Services', 'Banks, insurance, financial planning', 'dollar-sign'),
('Arts & Crafts', 'Art supplies, craft stores, creative services', 'palette'),
('Pet Services', 'Pet stores, veterinary services, pet grooming', 'paw'),
('Agriculture', 'Farm supplies, agricultural equipment, livestock', 'tractor'),
('Construction', 'Building materials, construction services, tools', 'hammer'),
('Transportation', 'Logistics, delivery services, transportation', 'truck'),
('Other', 'Miscellaneous categories not covered above', 'ellipsis');

-- Create junction table for store-category mappings (many-to-many)
CREATE TABLE IF NOT EXISTS store_category_mappings (
    id SERIAL PRIMARY KEY,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES store_categories(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(store_id, category_id)
);

-- Create indexes for better performance
CREATE INDEX IF NOT EXISTS idx_store_category_mappings_store_id ON store_category_mappings(store_id);
CREATE INDEX IF NOT EXISTS idx_store_category_mappings_category_id ON store_category_mappings(category_id);
CREATE INDEX IF NOT EXISTS idx_store_categories_name ON store_categories(name);
CREATE INDEX IF NOT EXISTS idx_store_categories_is_active ON store_categories(is_active);

-- Add trigger for updated_at
CREATE OR REPLACE FUNCTION update_store_categories_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trigger_store_categories_updated_at
    BEFORE UPDATE ON store_categories
    FOR EACH ROW
    EXECUTE FUNCTION update_store_categories_updated_at();

-- Add comments
COMMENT ON TABLE store_categories IS 'Predefined categories that stores can be associated with';
COMMENT ON TABLE store_category_mappings IS 'Many-to-many relationship between stores and categories';