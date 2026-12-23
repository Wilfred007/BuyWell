-- Create the enum type
DO $$ BEGIN
    CREATE TYPE call_availability_mode AS ENUM ('always', 'online_only', 'offline_only', 'disabled');
EXCEPTION
    WHEN duplicate_object THEN null;
END $$;

-- Add the new column with a default value
DO $$ BEGIN
    ALTER TABLE call_settings ADD COLUMN availability_mode call_availability_mode NOT NULL DEFAULT 'disabled'::call_availability_mode;
EXCEPTION
    WHEN duplicate_column THEN null;
END $$;

-- Set the initial values based on existing boolean columns (skip if columns don't exist)
DO $$ BEGIN
    IF EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = 'call_settings' AND column_name = 'online_calls_enabled') THEN
        UPDATE call_settings 
        SET availability_mode = CASE
            WHEN online_calls_enabled = true AND offline_calls_enabled = true THEN 'always'::call_availability_mode
            WHEN online_calls_enabled = true AND offline_calls_enabled = false THEN 'online_only'::call_availability_mode
            WHEN online_calls_enabled = false AND offline_calls_enabled = true THEN 'offline_only'::call_availability_mode
            ELSE 'disabled'::call_availability_mode
        END;
        
        -- Drop the old columns
        ALTER TABLE call_settings DROP COLUMN online_calls_enabled;
        ALTER TABLE call_settings DROP COLUMN offline_calls_enabled;
    END IF;
END $$;

-- Add comment for documentation
COMMENT ON COLUMN call_settings.availability_mode IS 'Controls when calls are accepted based on online status';