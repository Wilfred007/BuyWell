-- Idempotent follow-up for environments where 20251101190850 could not run
-- (e.g. products.approval_status already existed). Safe when the original migration already ran (IF NOT EXISTS no-ops).

ALTER TABLE products
    ADD COLUMN IF NOT EXISTS approval_status VARCHAR(20) NOT NULL DEFAULT 'pending',
    ADD COLUMN IF NOT EXISTS approval_reason TEXT,
    ADD COLUMN IF NOT EXISTS approved_by UUID REFERENCES admins(id),
    ADD COLUMN IF NOT EXISTS approved_at TIMESTAMPTZ;

ALTER TABLE services
    ADD COLUMN IF NOT EXISTS approval_status VARCHAR(20) NOT NULL DEFAULT 'pending',
    ADD COLUMN IF NOT EXISTS approval_reason TEXT,
    ADD COLUMN IF NOT EXISTS approved_by UUID REFERENCES admins(id),
    ADD COLUMN IF NOT EXISTS approved_at TIMESTAMPTZ;

CREATE INDEX IF NOT EXISTS idx_products_approval_status ON products(approval_status);
CREATE INDEX IF NOT EXISTS idx_services_approval_status ON services(approval_status);

UPDATE products SET approval_status = 'approved' WHERE approval_status = 'pending';
UPDATE services SET approval_status = 'approved' WHERE approval_status = 'pending';
