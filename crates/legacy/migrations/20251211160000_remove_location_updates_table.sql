-- Remove location_updates table (location updates stored in Redis with TTL for privacy)
-- This migration drops the location_updates table as we're using Redis instead

-- Drop indexes first
DROP INDEX IF EXISTS idx_location_updates_timestamp;
DROP INDEX IF EXISTS idx_location_updates_session;

-- Drop the location_updates table
DROP TABLE IF EXISTS location_updates;

-- Add comment to location_sharing_sessions table to document Redis storage
COMMENT ON TABLE location_sharing_sessions IS 'Tracks active location sharing sessions between users. Location updates are stored in Redis with TTL (based on session duration) for privacy - no persistent database storage.';
