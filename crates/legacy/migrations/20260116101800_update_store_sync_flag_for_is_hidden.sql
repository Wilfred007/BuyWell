-- Migration to update store sync trigger function to include is_hidden changes
-- This ensures that when a store's visibility is toggled, it gets marked for Typesense sync

-- Update the store sync trigger function to include is_hidden changes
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
        NEW.contact_email IS DISTINCT FROM OLD.contact_email OR
        NEW.is_hidden IS DISTINCT FROM OLD.is_hidden
    ) THEN
        NEW.needs_typesense_sync := true;
    END IF;
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;
