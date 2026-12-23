-- Create services table
CREATE TABLE IF NOT EXISTS services (
    id SERIAL PRIMARY KEY,
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    service_name VARCHAR(255) NOT NULL,
    category_id INTEGER NOT NULL REFERENCES user_categories(id),
    description TEXT,
    min_price DECIMAL(10, 2) NOT NULL CHECK (min_price >= 0),
    max_price DECIMAL(10, 2) CHECK (max_price IS NULL OR max_price >= min_price),
    status VARCHAR(20) NOT NULL CHECK (status IN ('Available', 'Unavailable')) DEFAULT 'Available',
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    needs_typesense_sync BOOLEAN DEFAULT true,
    last_synced_at TIMESTAMPTZ
);

-- Create service_images table
CREATE TABLE IF NOT EXISTS service_images (
    id SERIAL PRIMARY KEY,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    image_id VARCHAR(255) NOT NULL,
    image_order INTEGER DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Create indexes for better performance
CREATE INDEX IF NOT EXISTS services_store_id_idx ON services(store_id);
CREATE INDEX IF NOT EXISTS services_category_id_idx ON services(category_id);
CREATE INDEX IF NOT EXISTS services_status_idx ON services(status);
CREATE INDEX IF NOT EXISTS services_price_range_idx ON services(min_price, max_price);
CREATE INDEX IF NOT EXISTS service_images_service_id_idx ON service_images(service_id);
CREATE INDEX IF NOT EXISTS service_images_order_idx ON service_images(service_id, image_order);

-- Add constraint to limit maximum 5 images per service
CREATE OR REPLACE FUNCTION check_service_image_limit()
RETURNS TRIGGER AS $$
BEGIN
    IF (SELECT COUNT(*) FROM service_images WHERE service_id = NEW.service_id) >= 5 THEN
        RAISE EXCEPTION 'A service cannot have more than 5 images';
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS service_image_limit_trigger ON service_images;
CREATE TRIGGER service_image_limit_trigger
    BEFORE INSERT ON service_images
    FOR EACH ROW
    EXECUTE FUNCTION check_service_image_limit();

-- Add updated_at trigger for services table
CREATE OR REPLACE FUNCTION update_services_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS services_updated_at_trigger ON services;
CREATE TRIGGER services_updated_at_trigger
    BEFORE UPDATE ON services
    FOR EACH ROW
    EXECUTE FUNCTION update_services_updated_at();
