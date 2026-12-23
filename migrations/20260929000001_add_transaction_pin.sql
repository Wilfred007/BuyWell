-- Transaction PIN state on users. The legacy database already has
-- transaction_pin_hash (Argon2 PHC string), so IF NOT EXISTS keeps this a no-op
-- there and creates it on a fresh database. The three pin_* columns are new:
-- the wrong-guess counter and lock that stop enumeration of a six-digit PIN,
-- and the short window a verified reset OTP opens. Purely additive; the
-- deployed legacy code ignores them. No money columns.
SET lock_timeout = '5s';

ALTER TABLE users
    ADD COLUMN IF NOT EXISTS transaction_pin_hash       TEXT,
    ADD COLUMN IF NOT EXISTS pin_failed_attempts        INTEGER NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS pin_locked_until           TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS pin_reset_authorized_until TIMESTAMPTZ;
