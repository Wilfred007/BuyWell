-- Create keyword_suggestions table for user-submitted keyword suggestions
-- Migration: 20260609000000_create_keyword_suggestions

CREATE TABLE IF NOT EXISTS keyword_suggestions (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    name VARCHAR(255) NOT NULL,
    description TEXT NOT NULL,
    category_id INTEGER NOT NULL REFERENCES user_categories(id),
    suggested_vendors JSONB,
    status VARCHAR(50) NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'approved', 'rejected')),
    reviewed_by UUID REFERENCES users(id),
    reviewed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_keyword_suggestions_user_id ON keyword_suggestions(user_id);
CREATE INDEX IF NOT EXISTS idx_keyword_suggestions_status ON keyword_suggestions(status);
CREATE INDEX IF NOT EXISTS idx_keyword_suggestions_category_id ON keyword_suggestions(category_id);
CREATE INDEX IF NOT EXISTS idx_keyword_suggestions_created_at ON keyword_suggestions(created_at DESC);

-- Add comments for documentation
COMMENT ON TABLE keyword_suggestions IS 'Stores user-submitted keyword suggestions for platform review';
COMMENT ON COLUMN keyword_suggestions.name IS 'Suggested keyword name (e.g., "Electrician")';
COMMENT ON COLUMN keyword_suggestions.description IS 'User explanation of why this keyword would be useful';
COMMENT ON COLUMN keyword_suggestions.category_id IS 'Category this keyword should belong to';
COMMENT ON COLUMN keyword_suggestions.suggested_vendors IS 'Optional array of vendor IDs that could be associated with this keyword';
COMMENT ON COLUMN keyword_suggestions.status IS 'Review status: pending (awaiting review), approved (accepted), rejected (declined)';
