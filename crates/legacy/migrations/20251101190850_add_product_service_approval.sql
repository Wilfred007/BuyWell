-- Add approval fields to products table
ALTER TABLE products 
    ADD COLUMN approval_status VARCHAR(20) NOT NULL DEFAULT 'pending' CHECK (approval_status IN ('pending', 'approved', 'declined')),
    ADD COLUMN approval_reason TEXT,
    ADD COLUMN approved_by UUID REFERENCES admins(id),
    ADD COLUMN approved_at TIMESTAMPTZ;

-- Add approval fields to services table
ALTER TABLE services 
    ADD COLUMN approval_status VARCHAR(20) NOT NULL DEFAULT 'pending' CHECK (approval_status IN ('pending', 'approved', 'declined')),
    ADD COLUMN approval_reason TEXT,
    ADD COLUMN approved_by UUID REFERENCES admins(id),
    ADD COLUMN approved_at TIMESTAMPTZ;

-- Create indexes for efficient querying
CREATE INDEX IF NOT EXISTS idx_products_approval_status ON products(approval_status);
CREATE INDEX IF NOT EXISTS idx_services_approval_status ON services(approval_status);

-- Update existing products and services to 'approved' status (assuming existing ones are already approved)
UPDATE products SET approval_status = 'approved' WHERE approval_status = 'pending';
UPDATE services SET approval_status = 'approved' WHERE approval_status = 'pending';

