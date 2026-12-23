-- Migration to add country field to users table
-- Created on April 30, 2025

-- Add the country column to users table
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS country VARCHAR(100);

-- Add an index for improved query performance on country lookups (optional)
CREATE INDEX IF NOT EXISTS idx_users_country ON users(country);

-- Comment explaining the migration
COMMENT ON COLUMN users.country IS 'The country where the user is located';
