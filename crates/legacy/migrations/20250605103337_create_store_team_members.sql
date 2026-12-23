-- Create store team members table
CREATE TABLE store_team_members (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    role VARCHAR(50) NOT NULL CHECK (role IN ('SuperAdmin', 'StoreAdmin', 'CloneManager', 'ProductManager', 'Staff', 'Viewer')),
    permissions JSONB NOT NULL DEFAULT '{}'::jsonb,
    invited_by UUID REFERENCES users(id),
    invited_at TIMESTAMP WITH TIME ZONE,
    joined_at TIMESTAMP WITH TIME ZONE,
    status VARCHAR(20) DEFAULT 'active' CHECK (status IN ('pending', 'active', 'suspended', 'removed')),
    created_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE DEFAULT NOW(),
    UNIQUE(store_id, user_id)
);

-- Create indexes
CREATE INDEX IF NOT EXISTS idx_store_team_members_store_id ON store_team_members(store_id);
CREATE INDEX IF NOT EXISTS idx_store_team_members_user_id ON store_team_members(user_id);
CREATE INDEX IF NOT EXISTS idx_store_team_members_role ON store_team_members(role);
CREATE INDEX IF NOT EXISTS idx_store_team_members_status ON store_team_members(status);
CREATE INDEX IF NOT EXISTS idx_store_team_members_invited_by ON store_team_members(invited_by);

-- Create trigger for updated_at
CREATE TRIGGER trigger_store_team_members_updated_at
    BEFORE UPDATE ON store_team_members
    FOR EACH ROW
    EXECUTE FUNCTION update_stores_updated_at();