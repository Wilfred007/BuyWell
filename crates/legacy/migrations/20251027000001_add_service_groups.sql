-- Create tables for service-related groups relationships

-- Table to store service complimentary groups
CREATE TABLE IF NOT EXISTS service_complimentary_groups (
    id SERIAL PRIMARY KEY,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id),
    min_selections INTEGER NOT NULL DEFAULT 0,
    max_selections INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Add index for faster lookup
CREATE INDEX IF NOT EXISTS service_complimentary_groups_service_id_idx ON service_complimentary_groups(service_id);
CREATE INDEX IF NOT EXISTS service_complimentary_groups_group_id_idx ON service_complimentary_groups(group_id);

-- Table to store service extras groups
CREATE TABLE IF NOT EXISTS service_extras_groups (
    id SERIAL PRIMARY KEY,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Add index for faster lookup
CREATE INDEX IF NOT EXISTS service_extras_groups_service_id_idx ON service_extras_groups(service_id);
CREATE INDEX IF NOT EXISTS service_extras_groups_group_id_idx ON service_extras_groups(group_id);

