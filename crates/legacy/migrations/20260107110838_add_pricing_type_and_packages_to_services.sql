-- Add pricing_type column to services table
ALTER TABLE services 
ADD COLUMN pricing_type VARCHAR(20) CHECK (pricing_type IN ('hourly', 'fixed_price'));

-- Create service_packages table
CREATE TABLE IF NOT EXISTS service_packages (
    id SERIAL PRIMARY KEY,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    package_name VARCHAR(255) NOT NULL,
    package_description TEXT,
    package_price DECIMAL(10, 2) NOT NULL CHECK (package_price >= 0),
    package_status VARCHAR(20) NOT NULL CHECK (package_status IN ('available', 'unavailable')) DEFAULT 'available',
    image_id VARCHAR(255),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Create indexes for service_packages
CREATE INDEX IF NOT EXISTS service_packages_service_id_idx ON service_packages(service_id);
CREATE INDEX IF NOT EXISTS service_packages_status_idx ON service_packages(package_status);
CREATE INDEX IF NOT EXISTS service_packages_service_status_idx ON service_packages(service_id, package_status);

-- Add updated_at trigger for service_packages table
CREATE OR REPLACE FUNCTION update_service_packages_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

CREATE TRIGGER service_packages_updated_at_trigger
    BEFORE UPDATE ON service_packages
    FOR EACH ROW
    EXECUTE FUNCTION update_service_packages_updated_at();

-- Migrate existing data: Set default pricing_type based on existing price structure
-- If max_price exists, assume it was hourly pricing, otherwise fixed_price
UPDATE services 
SET pricing_type = CASE 
    WHEN max_price IS NOT NULL THEN 'hourly'
    ELSE 'fixed_price'
END
WHERE pricing_type IS NULL;

-- For services with fixed_price, create a package from min_price
INSERT INTO service_packages (service_id, package_name, package_description, package_price, package_status)
SELECT 
    id,
    service_name || ' Package',
    description,
    min_price,
    status
FROM services
WHERE pricing_type = 'fixed_price' AND min_price > 0;

-- Now we can set pricing_type to NOT NULL since all rows have values
ALTER TABLE services 
ALTER COLUMN pricing_type SET NOT NULL,
ALTER COLUMN pricing_type SET DEFAULT 'fixed_price';

-- Drop the price_range index since we're removing min_price and max_price
DROP INDEX IF EXISTS services_price_range_idx;

-- Remove min_price and max_price columns
ALTER TABLE services 
DROP COLUMN IF EXISTS min_price,
DROP COLUMN IF EXISTS max_price;
