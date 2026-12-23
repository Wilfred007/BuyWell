-- Migration to add call questionnaire fields to calls table
-- This stores pre-call questionnaire data that users must complete before initiating a call

-- Create enum for call intent type
DO $$ BEGIN
    CREATE TYPE call_intent_type AS ENUM ('browsing_inquiry', 'ready_to_buy', 'enquiry');
EXCEPTION
    WHEN duplicate_object THEN null;
END $$;

-- If enum already exists, add 'enquiry' if it doesn't exist
DO $$ 
BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_enum 
        WHERE enumlabel = 'enquiry' 
        AND enumtypid = (SELECT oid FROM pg_type WHERE typname = 'call_intent_type')
    ) THEN
        ALTER TYPE call_intent_type ADD VALUE 'enquiry';
    END IF;
END $$;

-- Create enum for urgency level
DO $$ BEGIN
    CREATE TYPE call_urgency_level AS ENUM ('very_urgent', 'somewhat_urgent', 'not_urgent');
EXCEPTION
    WHEN duplicate_object THEN null;
END $$;

-- Create enum for location type
DO $$ BEGIN
    CREATE TYPE call_location_type AS ENUM ('home', 'office', 'other');
EXCEPTION
    WHEN duplicate_object THEN null;
END $$;

-- Create enum for frequency type
DO $$ BEGIN
    CREATE TYPE call_frequency_type AS ENUM ('once', 'occasionally', 'very_often');
EXCEPTION
    WHEN duplicate_object THEN null;
END $$;

-- Add questionnaire fields to calls table
ALTER TABLE calls 
ADD COLUMN IF NOT EXISTS intent_type call_intent_type,
ADD COLUMN IF NOT EXISTS request_description TEXT,
ADD COLUMN IF NOT EXISTS urgency_level call_urgency_level,
ADD COLUMN IF NOT EXISTS is_one_time BOOLEAN,
ADD COLUMN IF NOT EXISTS location_type call_location_type,
ADD COLUMN IF NOT EXISTS frequency_type call_frequency_type,
ADD COLUMN IF NOT EXISTS questionnaire_confirmed BOOLEAN NOT NULL DEFAULT FALSE;

-- Add comments for documentation
COMMENT ON COLUMN calls.intent_type IS 'User intent: browsing_inquiry or ready_to_buy';
COMMENT ON COLUMN calls.request_description IS 'User description of their request (minimum 100 characters)';
COMMENT ON COLUMN calls.urgency_level IS 'How urgent the request is: very_urgent, somewhat_urgent, or not_urgent';
COMMENT ON COLUMN calls.is_one_time IS 'Whether this is a one-time request (true) or recurring (false)';
COMMENT ON COLUMN calls.location_type IS 'Where the product/service is needed: home, office, or other';
COMMENT ON COLUMN calls.frequency_type IS 'How often the product/service is needed: once, occasionally, or very_often';
COMMENT ON COLUMN calls.questionnaire_confirmed IS 'Whether user confirmed completion of questionnaire';
