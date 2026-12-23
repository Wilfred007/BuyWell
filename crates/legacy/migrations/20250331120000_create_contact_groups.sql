-- Migration: Create contact_groups table
CREATE TABLE IF NOT EXISTS contact_groups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    creator_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    group_name VARCHAR(255) NOT NULL,
    description TEXT,
    group_type VARCHAR(50) NOT NULL DEFAULT 'personal',
    is_private BOOLEAN NOT NULL DEFAULT true,
    group_image_id VARCHAR(255),
    max_members INTEGER NOT NULL DEFAULT 1000,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_contact_groups_creator_id ON contact_groups(creator_id);
CREATE INDEX IF NOT EXISTS idx_contact_groups_type ON contact_groups(group_type);
CREATE INDEX IF NOT EXISTS idx_contact_groups_private ON contact_groups(is_private);
CREATE INDEX IF NOT EXISTS idx_contact_groups_updated_at ON contact_groups(updated_at DESC);

-- Auto-update updated_at on row change
CREATE OR REPLACE FUNCTION update_updated_at_column()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trg_contact_groups_updated_at
    BEFORE UPDATE ON contact_groups
    FOR EACH ROW EXECUTE FUNCTION update_updated_at_column();