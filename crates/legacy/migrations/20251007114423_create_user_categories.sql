-- Create user categories table for personal categories
-- This allows users to create their own private categories

-- Create user_categories table
CREATE TABLE user_categories (
    id SERIAL PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name VARCHAR(255) NOT NULL,
    description TEXT,
    icon VARCHAR(500), -- Image path/URL for category icon
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    -- Ensure unique category names per user
    UNIQUE(user_id, name)
);

-- Update store_category_assignments to support both system and user categories
-- Add columns to distinguish between system categories and user categories
ALTER TABLE store_category_assignments 
ADD COLUMN category_type VARCHAR(20) NOT NULL DEFAULT 'system',
ADD COLUMN user_category_id INTEGER REFERENCES user_categories(id) ON DELETE CASCADE;

-- Add constraint to ensure either system category or user category is set, but not both
ALTER TABLE store_category_assignments 
ADD CONSTRAINT check_category_type 
CHECK (
    (category_type = 'system' AND category_id IS NOT NULL AND user_category_id IS NULL) OR
    (category_type = 'user' AND category_id IS NULL AND user_category_id IS NOT NULL)
);

-- Make category_id nullable since we now support user categories too
ALTER TABLE store_category_assignments 
ALTER COLUMN category_id DROP NOT NULL;

-- Create indexes for better performance
CREATE INDEX IF NOT EXISTS idx_user_categories_user_id ON user_categories(user_id);
CREATE INDEX IF NOT EXISTS idx_user_categories_name ON user_categories(name);
CREATE INDEX IF NOT EXISTS idx_store_category_assignments_category_type ON store_category_assignments(category_type);
CREATE INDEX IF NOT EXISTS idx_store_category_assignments_user_category_id ON store_category_assignments(user_category_id);

-- Create updated_at trigger for user_categories
CREATE TRIGGER update_user_categories_updated_at
    BEFORE UPDATE ON user_categories
    FOR EACH ROW
    EXECUTE FUNCTION update_updated_at_column();

-- Add comments for documentation
COMMENT ON TABLE user_categories IS 'Personal categories created by users, visible only to the creator';
COMMENT ON COLUMN user_categories.user_id IS 'The user who created this category';
COMMENT ON COLUMN user_categories.name IS 'Category name (must be unique per user)';
COMMENT ON COLUMN user_categories.description IS 'Optional description of the category';
COMMENT ON COLUMN user_categories.icon IS 'Path or URL to category icon image';

COMMENT ON COLUMN store_category_assignments.category_type IS 'Type of category: system or user';
COMMENT ON COLUMN store_category_assignments.user_category_id IS 'Reference to user_categories for personal categories';