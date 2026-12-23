-- Refactor category system: Drop old tables and create new structure
-- This migration drops store_categories and product_categories, then creates new simplified structure

-- First, drop foreign key constraints and dependent tables
DROP TABLE IF EXISTS store_category_mappings CASCADE;

-- Drop the old category tables
DROP TABLE IF EXISTS store_categories CASCADE;
DROP TABLE IF EXISTS product_categories CASCADE;
DROP TABLE IF EXISTS store_categories_new CASCADE;

-- Drop any views that depend on the old tables
DROP VIEW IF EXISTS store_available_product_categories CASCADE;

-- Create new simplified store_category_mappings table
CREATE TABLE store_category_mappings (
    id SERIAL PRIMARY KEY,
    name VARCHAR(255) NOT NULL UNIQUE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Create new product_categories table with enhanced structure
CREATE TABLE product_categories (
    id SERIAL PRIMARY KEY,
    name VARCHAR(255) NOT NULL UNIQUE,
    description TEXT,
    icon VARCHAR(500), -- Image path/URL for category icon
    is_active BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW()
);

-- Insert default store category mappings
INSERT INTO store_category_mappings (name) VALUES
    ('Restaurant'),
    ('Retail'),
    ('Grocery'),
    ('Pharmacy'),
    ('Electronics'),
    ('Fashion'),
    ('Beauty'),
    ('Home & Garden'),
    ('Sports'),
    ('Books'),
    ('Automotive'),
    ('Health & Wellness');

-- Insert default product categories
INSERT INTO product_categories (name, description, is_active) VALUES
    ('Food & Beverages', 'All types of food and drinks', true),
    ('Electronics', 'Electronic devices and accessories', true),
    ('Clothing', 'Apparel and fashion items', true),
    ('Health & Beauty', 'Health and beauty products', true),
    ('Home & Garden', 'Home improvement and garden items', true),
    ('Sports & Outdoors', 'Sports equipment and outdoor gear', true),
    ('Books & Media', 'Books, movies, music and media', true),
    ('Automotive', 'Car parts and automotive accessories', true),
    ('Toys & Games', 'Toys and gaming products', true),
    ('Office Supplies', 'Office and business supplies', true);

-- Create indexes for better performance
CREATE INDEX IF NOT EXISTS idx_store_category_mappings_name ON store_category_mappings(name);
CREATE INDEX IF NOT EXISTS idx_product_categories_name ON product_categories(name);
CREATE INDEX IF NOT EXISTS idx_product_categories_is_active ON product_categories(is_active);

-- Create updated_at triggers
CREATE OR REPLACE FUNCTION update_updated_at_column()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ language 'plpgsql';

CREATE TRIGGER update_store_category_mappings_updated_at
    BEFORE UPDATE ON store_category_mappings
    FOR EACH ROW
    EXECUTE FUNCTION update_updated_at_column();

CREATE TRIGGER update_product_categories_updated_at
    BEFORE UPDATE ON product_categories
    FOR EACH ROW
    EXECUTE FUNCTION update_updated_at_column();

-- Add comments for documentation
COMMENT ON TABLE store_category_mappings IS 'Simple store category mappings for store classification';
COMMENT ON TABLE product_categories IS 'Product categories with enhanced metadata including icons and descriptions';
COMMENT ON COLUMN product_categories.icon IS 'Path or URL to category icon image';
COMMENT ON COLUMN product_categories.description IS 'Detailed description of the category';