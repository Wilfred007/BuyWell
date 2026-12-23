-- Create snapshot tables for instant service add-ons
CREATE TABLE IF NOT EXISTS instant_service_snapshot_items (
    id SERIAL PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    price DECIMAL(12, 2) NOT NULL,
    image_id VARCHAR(255), -- Cloudflare image ID
    description TEXT,
    created_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS instant_service_snapshot_group_items (
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES instant_service_snapshot_items(id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, item_id)
);

-- Index for performance
CREATE INDEX IF NOT EXISTS idx_instant_service_snapshot_group_items_group ON instant_service_snapshot_group_items(group_id);
