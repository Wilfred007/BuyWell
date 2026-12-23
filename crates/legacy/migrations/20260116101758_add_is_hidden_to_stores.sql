-- Migration to add is_hidden column to stores table
-- This allows store owners to hide their stores from public listings

ALTER TABLE stores 
ADD COLUMN IF NOT EXISTS is_hidden BOOLEAN NOT NULL DEFAULT FALSE;

-- Create index on is_hidden for faster filtering
CREATE INDEX IF NOT EXISTS idx_stores_is_hidden ON stores(is_hidden) WHERE is_hidden = TRUE;

-- Add comment for documentation
COMMENT ON COLUMN stores.is_hidden IS 'Whether the store is hidden from public listings. Store owners can still see their hidden stores.';
