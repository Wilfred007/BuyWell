-- Add image_id columns to stores table
ALTER TABLE stores
    ADD COLUMN IF NOT EXISTS logo_image_id VARCHAR(64),
    ADD COLUMN IF NOT EXISTS banner_image_id VARCHAR(64);

-- Create indices for faster lookups
CREATE INDEX IF NOT EXISTS idx_stores_logo_image_id ON stores(logo_image_id);
CREATE INDEX IF NOT EXISTS idx_stores_banner_image_id ON stores(banner_image_id);

-- Add comment explaining the transition
COMMENT ON TABLE stores IS 'Store table with both URL and image_id columns. In the future, URL columns may be deprecated in favor of dynamically generating URLs from image_ids.';