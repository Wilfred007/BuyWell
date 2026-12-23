-- Create favourites tables for keywords and categories
-- Migration: 20260609100000_create_favourites_tables

-- Keyword favourites table
CREATE TABLE IF NOT EXISTS keyword_favourites (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    keyword_id UUID NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, keyword_id)
);

-- Category favourites table
CREATE TABLE IF NOT EXISTS category_favourites (
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    category_id INTEGER NOT NULL REFERENCES user_categories(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (user_id, category_id)
);

-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_keyword_favourites_user_id ON keyword_favourites(user_id);
CREATE INDEX IF NOT EXISTS idx_keyword_favourites_keyword_id ON keyword_favourites(keyword_id);
CREATE INDEX IF NOT EXISTS idx_keyword_favourites_created_at ON keyword_favourites(created_at DESC);

CREATE INDEX IF NOT EXISTS idx_category_favourites_user_id ON category_favourites(user_id);
CREATE INDEX IF NOT EXISTS idx_category_favourites_category_id ON category_favourites(category_id);
CREATE INDEX IF NOT EXISTS idx_category_favourites_created_at ON category_favourites(created_at DESC);

-- Add comments for documentation
COMMENT ON TABLE keyword_favourites IS 'Stores user favourited keywords';
COMMENT ON TABLE category_favourites IS 'Stores user favourited categories';
