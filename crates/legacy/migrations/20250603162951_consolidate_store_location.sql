-- Add location fields to stores table
ALTER TABLE stores 
    ADD COLUMN IF NOT EXISTS location VARCHAR(255),
    ADD COLUMN IF NOT EXISTS address TEXT,
    ADD COLUMN IF NOT EXISTS latitude DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS longitude DOUBLE PRECISION;

-- Copy data from store_locations to stores (taking the first location for each store)
UPDATE stores 
SET 
    location = sl.name,
    address = sl.address,
    latitude = sl.latitude,
    longitude = sl.longitude
FROM (
    SELECT DISTINCT ON (store_id) 
        store_id, name, address, latitude, longitude
    FROM store_locations 
    ORDER BY store_id, created_at ASC
) sl
WHERE stores.id = sl.store_id;

-- Drop the store_locations table
DROP TABLE IF EXISTS store_locations CASCADE;

-- Add indices for the new columns
CREATE INDEX IF NOT EXISTS idx_stores_location ON stores(location);
CREATE INDEX IF NOT EXISTS idx_stores_latitude_longitude ON stores(latitude, longitude);

COMMENT ON TABLE stores IS 'Stores table with consolidated location information';