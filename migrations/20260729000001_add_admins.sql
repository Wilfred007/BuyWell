-- Admin accounts for the new-stack admin auth (email + password + email-OTP
-- 2FA). Separate aggregate from `users` (which stay passwordless): admins carry
-- an email and an Argon2id password hash. `status`/lockout are auth state, not
-- money. This is the NEW stack's own `admins`; the legacy admins table is
-- untouched (legacy admin login stays fail-closed, slice E1). No money columns.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS admins (
    id              UUID PRIMARY KEY,
    email           TEXT NOT NULL UNIQUE,          -- normalised lowercase
    password_hash   TEXT NOT NULL,                 -- Argon2id PHC string
    status          TEXT NOT NULL DEFAULT 'active',
    failed_attempts INTEGER NOT NULL DEFAULT 0,
    locked_until    TIMESTAMPTZ,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
