-- Admin second-factor OTP challenges (the emailed code in step 2 of admin 2FA).
-- Dedicated table (not shared with the phone `otp_challenges`) so the user and
-- admin OTP stores stay isolated. code_hash is the raw HMAC-SHA256 digest
-- (bytea), never the code. Single-use via consumed_at; attempt-capped. Keyed by
-- admin, so no phone/purpose columns. CASCADE from admins is non-financial auth
-- state. No money columns.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS admin_otp_challenges (
    id           UUID PRIMARY KEY,
    admin_id     UUID NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
    code_hash    BYTEA NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    attempts     INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL,
    consumed_at  TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Serves the "latest unconsumed challenge for this admin" lookup in the verify
-- path (WHERE admin_id = $1 AND consumed_at IS NULL ORDER BY created_at DESC).
CREATE INDEX IF NOT EXISTS idx_admin_otp_challenges_admin_active
    ON admin_otp_challenges (admin_id, consumed_at, created_at DESC);
