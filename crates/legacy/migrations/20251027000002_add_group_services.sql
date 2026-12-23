-- Create group_services join table to connect groups with services
-- This allows groups to contain both products and services

-- Create a join table for Group-Service associations
CREATE TABLE IF NOT EXISTS group_services (
    group_id INTEGER NOT NULL REFERENCES groups(id) ON DELETE CASCADE,
    service_id INTEGER NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    PRIMARY KEY (group_id, service_id)
);

-- Create indexes for faster lookups (IF NOT EXISTS: safe if a prior run partially applied)
CREATE INDEX IF NOT EXISTS idx_group_services_group_id ON group_services(group_id);
CREATE INDEX IF NOT EXISTS idx_group_services_service_id ON group_services(service_id);

