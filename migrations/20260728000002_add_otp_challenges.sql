-- OTP challenges for phone->OTP auth. code_hash is the raw HMAC-SHA256 digest
-- (bytea), never the code. Single-use via consumed_at; attempt-capped. The
-- (phone_number, consumed_at) index serves the rate-limit count and active
-- lookups. No money columns.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS otp_challenges (
    id           UUID PRIMARY KEY,
    phone_number TEXT NOT NULL,
    code_hash    BYTEA NOT NULL,
    purpose      TEXT NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    attempts     INTEGER NOT NULL DEFAULT 0,
    max_attempts INTEGER NOT NULL,
    consumed_at  TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_otp_challenges_phone_active
    ON otp_challenges (phone_number, consumed_at);
