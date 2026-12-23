-- Ensure all users are discoverable by phone by default
-- This migration updates any existing users who might have discoverable_by_phone = false
-- and ensures the default remains true for all new users

-- Update all existing users to be discoverable by phone
UPDATE users 
SET discoverable_by_phone = true 
WHERE discoverable_by_phone = false OR discoverable_by_phone IS NULL;

-- Ensure the column default is always true (in case it was changed)
ALTER TABLE users 
    ALTER COLUMN discoverable_by_phone SET DEFAULT true;

-- Add a comment to document this is the default behavior
COMMENT ON COLUMN users.discoverable_by_phone IS 'Whether user can be discovered by phone number. Defaults to true for all users.';

