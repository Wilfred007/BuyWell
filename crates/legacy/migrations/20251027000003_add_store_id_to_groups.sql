-- Add store scoping to groups
ALTER TABLE groups
ADD COLUMN IF NOT EXISTS store_id UUID;

-- Backfill from product associations where possible
UPDATE groups g
SET store_id = p.store_id
FROM group_products gp
JOIN products p ON gp.product_id = p.id
WHERE gp.group_id = g.id AND g.store_id IS NULL;

-- Backfill from service associations where possible
UPDATE groups g
SET store_id = s.store_id
FROM group_services gs
JOIN services s ON gs.service_id = s.id
WHERE gs.group_id = g.id AND g.store_id IS NULL;

-- Add FK and index (leave nullable to avoid failing on legacy rows without associations)
DO $$ BEGIN
    ALTER TABLE groups
    ADD CONSTRAINT groups_store_id_fkey FOREIGN KEY (store_id) REFERENCES stores(id) ON DELETE CASCADE;
EXCEPTION WHEN duplicate_object THEN NULL; END $$;

CREATE INDEX IF NOT EXISTS idx_groups_store_id ON groups(store_id, id);