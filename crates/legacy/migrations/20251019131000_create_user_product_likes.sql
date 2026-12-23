-- Create user_product_likes table for tracking product likes
CREATE TABLE user_product_likes (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    
    -- Ensure a user can only like a product once
    UNIQUE(user_id, product_id)
);

-- Create indexes for better query performance
CREATE INDEX IF NOT EXISTS idx_user_product_likes_user_id ON user_product_likes(user_id);
CREATE INDEX IF NOT EXISTS idx_user_product_likes_product_id ON user_product_likes(product_id);
CREATE INDEX IF NOT EXISTS idx_user_product_likes_created_at ON user_product_likes(created_at);

-- Create trigger to update updated_at timestamp
CREATE OR REPLACE FUNCTION update_user_product_likes_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trigger_update_user_product_likes_updated_at
    BEFORE UPDATE ON user_product_likes
    FOR EACH ROW
    EXECUTE FUNCTION update_user_product_likes_updated_at();