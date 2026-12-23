-- Update the migration to use JSON for location
ALTER TABLE stores 
    ADD COLUMN IF NOT EXISTS location JSONB,  -- Changed from VARCHAR to JSONB
    ADD COLUMN IF NOT EXISTS address TEXT,
    ADD COLUMN IF NOT EXISTS latitude DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS longitude DOUBLE PRECISION;