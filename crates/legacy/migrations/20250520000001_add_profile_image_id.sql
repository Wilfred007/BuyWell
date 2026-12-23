-- Add profile_image_id column to users table
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS profile_image_id VARCHAR(64);

-- Create an index for faster lookups
CREATE INDEX IF NOT EXISTS idx_users_profile_image_id ON users(profile_image_id);