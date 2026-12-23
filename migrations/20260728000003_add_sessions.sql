-- Authentication sessions (refresh-token families) for identity slice B. A
-- session is opened on a successful verify-otp and ended by logout, the absolute
-- cap, or reuse detection. ON DELETE CASCADE from users is allowed: sessions are
-- non-financial auth state. No money.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS sessions (
    id                  UUID PRIMARY KEY,
    user_id             UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at          TIMESTAMPTZ NOT NULL,
    last_used_at        TIMESTAMPTZ NOT NULL,
    absolute_expires_at TIMESTAMPTZ NOT NULL,
    revoked_at          TIMESTAMPTZ,
    revoked_reason      TEXT,
    user_agent          TEXT,
    ip                  TEXT
);

CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions (user_id);
