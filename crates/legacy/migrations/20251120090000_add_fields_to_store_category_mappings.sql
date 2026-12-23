-- Add description and icon fields to store_category_mappings for richer metadata
ALTER TABLE store_category_mappings
    ADD COLUMN IF NOT EXISTS description TEXT,
    ADD COLUMN IF NOT EXISTS icon VARCHAR(500);

COMMENT ON COLUMN store_category_mappings.description IS 'Optional description displayed alongside the store category';
COMMENT ON COLUMN store_category_mappings.icon IS 'URL pointing to the Cloudflare-hosted image for the category';
