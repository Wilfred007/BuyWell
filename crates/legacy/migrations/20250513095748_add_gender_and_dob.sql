-- Migration to add gender and date_of_birth fields to users table

-- Create gender enum type if it doesn't exist
DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_type WHERE typname = 'gender_type') THEN
        CREATE TYPE gender_type AS ENUM ('Male', 'Female', 'Other', 'PreferNotToSay');
    END IF;
END
$$;

-- Add gender and date_of_birth columns to users table
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS gender gender_type,
    ADD COLUMN IF NOT EXISTS date_of_birth DATE;

-- Add index for date_of_birth for age-based queries
CREATE INDEX IF NOT EXISTS idx_users_date_of_birth ON users(date_of_birth);

-- Add comment for documentation
COMMENT ON COLUMN users.gender IS 'The gender of the user';
COMMENT ON COLUMN users.date_of_birth IS 'The date of birth of the user';