-- Add Typesense sync tracking fields to stores and products tables
ALTER TABLE stores 
    ADD COLUMN IF NOT EXISTS needs_typesense_sync BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN IF NOT EXISTS last_synced_at TIMESTAMP WITH TIME ZONE;

ALTER TABLE products 
    ADD COLUMN IF NOT EXISTS needs_typesense_sync BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN IF NOT EXISTS last_synced_at TIMESTAMP WITH TIME ZONE;

-- Create function to update needs_typesense_sync flag
CREATE OR REPLACE FUNCTION update_store_sync_flag()
RETURNS TRIGGER AS $$
BEGIN
    -- Only set needs_typesense_sync if relevant fields changed
    IF (
        NEW.name != OLD.name OR
        NEW.description IS DISTINCT FROM OLD.description OR
        NEW.logo_image_id IS DISTINCT FROM OLD.logo_image_id OR
        NEW.latitude IS DISTINCT FROM OLD.latitude OR
        NEW.longitude IS DISTINCT FROM OLD.longitude OR
        NEW.address IS DISTINCT FROM OLD.address OR
        NEW.status != OLD.status OR
        NEW.contact_email IS DISTINCT FROM OLD.contact_email
    ) THEN
        NEW.needs_typesense_sync := true;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE OR REPLACE FUNCTION update_product_sync_flag()
RETURNS TRIGGER AS $$
BEGIN
    -- Only set needs_typesense_sync if relevant fields changed
    IF (
        NEW.product_name != OLD.product_name OR
        NEW.description IS DISTINCT FROM OLD.description OR
        NEW.price != OLD.price OR
        NEW.category_id != OLD.category_id OR
        NEW.status != OLD.status
    ) THEN
        NEW.needs_typesense_sync := true;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

-- Create triggers to automatically update sync flag
DROP TRIGGER IF EXISTS store_sync_trigger ON stores;
CREATE TRIGGER store_sync_trigger
    BEFORE UPDATE ON stores
    FOR EACH ROW
    EXECUTE FUNCTION update_store_sync_flag();
DROP TRIGGER IF EXISTS product_sync_trigger ON products;
CREATE TRIGGER product_sync_trigger
    BEFORE UPDATE ON products
    FOR EACH ROW
    EXECUTE FUNCTION update_product_sync_flag();

-- Add indexes for efficient querying
CREATE INDEX IF NOT EXISTS idx_stores_needs_sync ON stores(needs_typesense_sync) WHERE needs_typesense_sync = true;
CREATE INDEX IF NOT EXISTS idx_products_needs_sync ON products(needs_typesense_sync) WHERE needs_typesense_sync = true;

-- Add comments for documentation
COMMENT ON COLUMN stores.needs_typesense_sync IS 'Flag indicating if store needs to be synced to Typesense';
COMMENT ON COLUMN stores.last_synced_at IS 'Timestamp of last successful sync to Typesense';
COMMENT ON COLUMN products.needs_typesense_sync IS 'Flag indicating if product needs to be synced to Typesense';
COMMENT ON COLUMN products.last_synced_at IS 'Timestamp of last successful sync to Typesense';
