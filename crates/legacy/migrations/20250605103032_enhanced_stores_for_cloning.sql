-- Add store cloning and hierarchy support
ALTER TABLE stores ADD COLUMN master_store_id UUID REFERENCES stores(id);
ALTER TABLE stores ADD COLUMN store_hierarchy_type VARCHAR(20) DEFAULT 'master' CHECK (store_hierarchy_type IN ('master', 'clone'));
ALTER TABLE stores ADD COLUMN cloned_profile_fields JSONB DEFAULT '{}'::jsonb;


-- Create indexes for performance
CREATE INDEX IF NOT EXISTS idx_stores_master_store_id ON stores(master_store_id);
CREATE INDEX IF NOT EXISTS idx_stores_hierarchy_type ON stores(store_hierarchy_type);
CREATE INDEX IF NOT EXISTS idx_stores_created_at ON stores(created_at);

-- Create trigger for updated_at
CREATE OR REPLACE FUNCTION update_stores_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER trigger_stores_updated_at
    BEFORE UPDATE ON stores
    FOR EACH ROW
    EXECUTE FUNCTION update_stores_updated_at();