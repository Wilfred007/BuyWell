-- Add last_synced_at column to keywords table for incremental sync tracking
ALTER TABLE keywords 
ADD COLUMN last_synced_at TIMESTAMPTZ;

-- Create index for efficient querying of unsynced/modified keywords
CREATE INDEX IF NOT EXISTS idx_keywords_last_synced_at ON keywords(last_synced_at);

-- Create index for efficient querying by updated_at for incremental sync
CREATE INDEX IF NOT EXISTS idx_keywords_updated_at ON keywords(updated_at);