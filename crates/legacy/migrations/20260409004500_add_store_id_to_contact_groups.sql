-- Add store_id to contact_groups to support business-linked groups
ALTER TABLE contact_groups ADD COLUMN IF NOT EXISTS store_id UUID REFERENCES stores(id) ON DELETE SET NULL;

-- Create index for store_id lookups
CREATE INDEX IF NOT EXISTS idx_contact_groups_store_id ON contact_groups(store_id);
