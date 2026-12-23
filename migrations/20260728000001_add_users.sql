-- Minimal users table owned by the new workspace (identity slice A). The legacy
-- database has its own users table; reconciling the two on a shared/prod
-- database is a Phase-0 concern (see the A0 plan). Locally and in #[sqlx::test]
-- the new workspace is isolated. No money columns.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS users (
    id             UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    phone_number   TEXT NOT NULL UNIQUE,
    phone_verified BOOLEAN NOT NULL DEFAULT FALSE,
    status         TEXT NOT NULL DEFAULT 'active',
    role           TEXT NOT NULL DEFAULT 'buyer',
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);
