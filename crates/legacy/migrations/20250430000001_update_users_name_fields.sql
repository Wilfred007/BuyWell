-- Migration to update users table from single 'name' field to separate 'first_name' and 'last_name' fields
-- And remove the 'username' field

-- 1. Add new columns
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS first_name VARCHAR(100),
    ADD COLUMN IF NOT EXISTS last_name VARCHAR(100);

-- 2. Migrate existing data (copy name to first_name as a fallback)
UPDATE users
SET first_name = name
WHERE first_name IS NULL AND name IS NOT NULL;

-- 3. Make the original column nullable (if you want to keep it for backward compatibility)
-- Alternatively, you can drop it completely with: ALTER TABLE users DROP COLUMN name;
ALTER TABLE users
    ALTER COLUMN name DROP NOT NULL;

-- 4. Drop the username column as it's no longer needed
ALTER TABLE users
    DROP COLUMN IF EXISTS username;

-- 5. Drop the index for username
DROP INDEX IF EXISTS idx_users_username;
