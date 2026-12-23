-- Extend conversation_encryption_keys to support per-member group encryption

-- Add columns for per-user encryption keys (for groups)
ALTER TABLE conversation_encryption_keys
ADD COLUMN IF NOT EXISTS user_id UUID REFERENCES users(id) ON DELETE CASCADE,
ADD COLUMN IF NOT EXISTS encrypted_key_for_user TEXT;

-- For backward compatibility: existing rows have user_id NULL (legacy 1:1 keys)
-- New group keys: one row per member with user_id set

-- Index for group key lookups
CREATE INDEX IF NOT EXISTS idx_conv_encryption_keys_user ON conversation_encryption_keys(conversation_id, user_id);

-- Index for user's keys across conversations
CREATE INDEX IF NOT EXISTS idx_conv_encryption_keys_by_user ON conversation_encryption_keys(user_id)
WHERE user_id IS NOT NULL;

-- Comments
COMMENT ON COLUMN conversation_encryption_keys.user_id IS 'NULL for legacy 1:1 keys, set for per-member group keys';
COMMENT ON COLUMN conversation_encryption_keys.encrypted_key_for_user IS 'Group symmetric key encrypted with this users public key';
