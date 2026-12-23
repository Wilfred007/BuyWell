-- Update OTPs table to support email addresses
-- Change phone_number column to support longer values for email addresses
ALTER TABLE otps ALTER COLUMN phone_number TYPE VARCHAR(255);

-- Add index for better performance on longer strings
DROP INDEX IF EXISTS idx_otps_phone_number;
CREATE INDEX IF NOT EXISTS idx_otps_phone_number ON otps(phone_number);

-- Add comment to clarify the column usage
COMMENT ON COLUMN otps.phone_number IS 'Can store phone numbers or email addresses depending on OTP type';