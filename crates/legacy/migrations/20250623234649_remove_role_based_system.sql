-- Remove role-based system and implement granular permissions

-- Step 1: Remove role constraint from store_team_members
ALTER TABLE store_team_members DROP CONSTRAINT IF EXISTS store_team_members_role_check;

-- Step 2: Drop the role column (after backing up data if needed)
ALTER TABLE store_team_members DROP COLUMN IF EXISTS role;

-- Step 3: Add invitation token fields for secure invitations
ALTER TABLE store_team_members 
ADD COLUMN IF NOT EXISTS invitation_token VARCHAR(255) UNIQUE,
ADD COLUMN IF NOT EXISTS invitation_expires_at TIMESTAMP WITH TIME ZONE;

-- Step 4: Update permissions structure to be more granular
-- (The permissions JSONB field already exists, we'll optimize its structure)

-- Step 5: Drop the permission_templates table entirely
DROP TABLE IF EXISTS permission_templates CASCADE;

-- Step 6: Create indexes for the new invitation system
CREATE INDEX IF NOT EXISTS idx_store_team_members_invitation_token 
ON store_team_members(invitation_token) WHERE invitation_token IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_store_team_members_invitation_expires 
ON store_team_members(invitation_expires_at) WHERE invitation_expires_at IS NOT NULL;

-- Step 7: Drop the role index since we removed the role column
DROP INDEX IF EXISTS idx_store_team_members_role;

-- Step 8: Add GIN index for efficient JSONB permission queries
CREATE INDEX IF NOT EXISTS idx_store_team_members_permissions_gin 
ON store_team_members USING GIN (permissions);

