-- Remove email and phone_number columns from store_team_members table
-- These columns are no longer needed as we join with users table to get this information

ALTER TABLE store_team_members 
DROP COLUMN IF EXISTS email,
DROP COLUMN IF EXISTS phone_number;
