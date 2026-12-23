-- Remove last_synced_at column from keywords table as part of keyword sync removal
ALTER TABLE keywords DROP COLUMN IF EXISTS last_synced_at;