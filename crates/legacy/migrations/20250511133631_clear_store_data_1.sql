-- Clear all data from the stores table
-- This is a temporary migration for development purposes

-- First clear any potential foreign key references to stores
-- Check if store_ratings table exists and clear it if it does
DO $$
BEGIN
    IF EXISTS (SELECT FROM pg_tables WHERE schemaname = 'public' AND tablename = 'store_ratings') THEN
        TRUNCATE TABLE store_ratings CASCADE;
    END IF;
END $$;

-- Clear all store data
TRUNCATE TABLE stores CASCADE;

-- Add a comment documenting this migration's purpose
COMMENT ON TABLE stores IS 'Store table that was cleared on 2025-05-11 for development purposes.';