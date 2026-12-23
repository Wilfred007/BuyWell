-- Add location column to store_team_members table
ALTER TABLE store_team_members 
ADD COLUMN IF NOT EXISTS location VARCHAR(255);

-- Create index for location queries
CREATE INDEX IF NOT EXISTS idx_store_team_members_location ON store_team_members(location) WHERE location IS NOT NULL;
