-- Migration to create call_settings table

-- Create call_settings table
CREATE TABLE IF NOT EXISTS call_settings (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    queue_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    online_calls_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    offline_calls_enabled BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    CONSTRAINT unique_user_call_settings UNIQUE (user_id)
);

-- Create index on user_id for faster lookups
CREATE INDEX IF NOT EXISTS idx_call_settings_user_id ON call_settings (user_id);

-- Create table for weekly schedule time slots
CREATE TABLE IF NOT EXISTS call_schedule_slots (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    call_settings_id UUID NOT NULL REFERENCES call_settings(id) ON DELETE CASCADE,
    day_of_week VARCHAR(10) NOT NULL CHECK (day_of_week IN ('Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday')),
    start_time TIME NOT NULL,
    end_time TIME NOT NULL,
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    CONSTRAINT valid_time_range CHECK (start_time < end_time)
);

-- Create index on call_settings_id for faster lookups
CREATE INDEX IF NOT EXISTS idx_call_schedule_slots_settings_id ON call_schedule_slots (call_settings_id);
-- Create index on day_of_week for filtering by day
CREATE INDEX IF NOT EXISTS idx_call_schedule_slots_day ON call_schedule_slots (day_of_week);

-- Add comments for documentation
COMMENT ON TABLE call_settings IS 'Stores user call preferences including queue settings and online/offline availability';
COMMENT ON TABLE call_schedule_slots IS 'Stores weekly schedule time slots for when users are available for calls';