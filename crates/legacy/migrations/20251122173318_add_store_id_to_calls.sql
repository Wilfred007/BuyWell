-- Add store_id column to calls table to track which store was called
-- This allows us to show the correct store profile during CallAccepted phase
ALTER TABLE calls ADD COLUMN store_id VARCHAR(255);

-- Create index on store_id for faster lookups
CREATE INDEX IF NOT EXISTS idx_calls_store_id ON calls(store_id);

-- Add comment for documentation
COMMENT ON COLUMN calls.store_id IS 'The store_id that was used to initiate this call (null for direct user-to-user calls)';
