-- Fix user_id constraint for invitation system
-- Allow NULL user_id for pending invitations where user doesn't exist yet

-- Step 1: Drop the NOT NULL constraint on user_id
ALTER TABLE store_team_members 
ALTER COLUMN user_id DROP NOT NULL;

-- Step 2: Update the foreign key constraint to handle NULL values properly
-- (PostgreSQL foreign keys automatically allow NULL values)

-- Step 3: Add a check constraint to ensure data integrity
-- Either user_id is provided (for existing users) OR invitation_token is provided (for pending invitations)
ALTER TABLE store_team_members 
ADD CONSTRAINT check_user_or_invitation 
CHECK (
    (user_id IS NOT NULL) OR 
    (invitation_token IS NOT NULL AND invitation_expires_at IS NOT NULL)
);

-- Step 4: Update the unique constraint to handle NULL user_id properly
-- Drop the existing unique constraint
ALTER TABLE store_team_members 
DROP CONSTRAINT IF EXISTS store_team_members_store_id_user_id_key;

-- Create a partial unique index that only applies when user_id is not null
CREATE UNIQUE INDEX IF NOT EXISTS idx_store_team_members_store_user_unique 
ON store_team_members(store_id, user_id) 
WHERE user_id IS NOT NULL;

-- Step 5: Create an index for invitation tokens to ensure uniqueness
-- (This was already created in the previous migration, but ensuring it exists)
CREATE UNIQUE INDEX IF NOT EXISTS idx_store_team_members_invitation_token_unique 
ON store_team_members(invitation_token) 
WHERE invitation_token IS NOT NULL;