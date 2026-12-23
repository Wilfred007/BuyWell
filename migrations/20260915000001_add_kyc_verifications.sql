-- BVN KYC audit records. The raw identifier is never persisted: only a
-- per-attempt salted Argon2 hash and provider-confirmed identity attributes.
SET lock_timeout = '5s';

CREATE TYPE kyc_status AS ENUM ('pending', 'verified', 'failed');

ALTER TABLE users
    ADD COLUMN kyc_identifier_hash TEXT;

CREATE TABLE kyc_verifications (
    id                UUID PRIMARY KEY,
    user_id           UUID NOT NULL REFERENCES users(id),
    identifier_type   TEXT NOT NULL,
    identifier_hash   TEXT,
    status            kyc_status NOT NULL DEFAULT 'pending',
    verification_data JSONB NOT NULL DEFAULT '{}'::jsonb,
    verified_at       TIMESTAMPTZ,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (user_id, identifier_type),
    CONSTRAINT kyc_verified_record_complete CHECK (
        status <> 'verified'
        OR (identifier_hash IS NOT NULL AND verified_at IS NOT NULL)
    )
);
