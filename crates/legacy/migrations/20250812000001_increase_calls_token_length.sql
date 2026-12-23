-- Increase token field length in calls table to accommodate longer JWT tokens
ALTER TABLE calls ALTER COLUMN token TYPE VARCHAR(4000);

-- Add comment to clarify the column usage
COMMENT ON COLUMN calls.token IS 'JWT token for call authentication - can be very long';