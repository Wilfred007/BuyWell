-- Create user_phone_hashes table to store hashed phone numbers for contact matching
CREATE TABLE IF NOT EXISTS user_phone_hashes (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    phone_hash VARCHAR(64) NOT NULL, -- SHA-256 produces 64 char hex string
    phone_normalized VARCHAR(20), -- For admin/debugging purposes only
    created_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMP WITH TIME ZONE NOT NULL DEFAULT NOW(),
    UNIQUE(user_id, phone_hash)
);

-- Add privacy settings to users table
ALTER TABLE users 
    ADD COLUMN IF NOT EXISTS discoverable_by_phone BOOLEAN NOT NULL DEFAULT true,
    ADD COLUMN IF NOT EXISTS contact_sync_enabled BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN IF NOT EXISTS last_contact_sync_at TIMESTAMP WITH TIME ZONE;

-- Create indexes for optimal query performance
CREATE INDEX IF NOT EXISTS idx_user_phone_hashes_hash ON user_phone_hashes(phone_hash);
CREATE INDEX IF NOT EXISTS idx_user_phone_hashes_user_id ON user_phone_hashes(user_id);
CREATE INDEX IF NOT EXISTS idx_users_discoverable_by_phone ON users(discoverable_by_phone) WHERE discoverable_by_phone = true;

-- Create trigger to update updated_at timestamp
CREATE OR REPLACE FUNCTION update_user_phone_hashes_updated_at()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ LANGUAGE plpgsql;

DROP TRIGGER IF EXISTS trigger_update_user_phone_hashes_updated_at ON user_phone_hashes;
CREATE TRIGGER trigger_update_user_phone_hashes_updated_at
    BEFORE UPDATE ON user_phone_hashes
    FOR EACH ROW
    EXECUTE FUNCTION update_user_phone_hashes_updated_at();

