-- Migration to create store hours tables
-- This enables stores to define their opening hours with weekly schedules

-- Create store_hours_settings table
CREATE TABLE IF NOT EXISTS store_hours_settings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    hours_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    timezone VARCHAR(100) NOT NULL DEFAULT 'UTC',
    auto_close_chats BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    CONSTRAINT unique_store_hours_settings UNIQUE (store_id)
);

-- Create index on store_id for faster lookups
CREATE INDEX IF NOT EXISTS idx_store_hours_settings_store_id ON store_hours_settings (store_id);

-- Create table for weekly schedule time slots
CREATE TABLE IF NOT EXISTS store_schedule_slots (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    store_hours_settings_id UUID NOT NULL REFERENCES store_hours_settings(id) ON DELETE CASCADE,
    day_of_week VARCHAR(10) NOT NULL CHECK (day_of_week IN ('Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday')),
    start_time TIME NOT NULL,
    end_time TIME NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    CONSTRAINT valid_time_range CHECK (start_time < end_time)
);

-- Create index on store_hours_settings_id for faster lookups
CREATE INDEX IF NOT EXISTS idx_store_schedule_slots_settings_id ON store_schedule_slots (store_hours_settings_id);
-- Create index on day_of_week for filtering by day
CREATE INDEX IF NOT EXISTS idx_store_schedule_slots_day ON store_schedule_slots (day_of_week);

-- Add comments for documentation
COMMENT ON TABLE store_hours_settings IS 'Stores store opening hours settings including timezone and enforcement preferences';
COMMENT ON TABLE store_schedule_slots IS 'Stores weekly schedule time slots for when stores are open for business';
COMMENT ON COLUMN store_hours_settings.hours_enabled IS 'Whether to enforce opening hours (false = always open)';
COMMENT ON COLUMN store_hours_settings.timezone IS 'Store timezone for interpreting schedule slots (e.g., Africa/Lagos)';
COMMENT ON COLUMN store_hours_settings.auto_close_chats IS 'Whether to automatically close chats when store closes';
