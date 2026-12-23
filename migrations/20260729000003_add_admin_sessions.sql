-- Admin authentication sessions (refresh-token families) — the parallel twin of
-- `sessions`, keyed by admin instead of user (the owner chose a parallel admin
-- session stack over generalising slice B, keeping the working user path
-- isolated). Opened on a successful admin verify-otp; ended by logout, the
-- absolute cap, or reuse detection. CASCADE from admins is non-financial auth
-- state. No money columns.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS admin_sessions (
    id                  UUID PRIMARY KEY,
    admin_id            UUID NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
    created_at          TIMESTAMPTZ NOT NULL,
    last_used_at        TIMESTAMPTZ NOT NULL,
    absolute_expires_at TIMESTAMPTZ NOT NULL,
    revoked_at          TIMESTAMPTZ,
    revoked_reason      TEXT,
    user_agent          TEXT,
    ip                  TEXT
);

CREATE INDEX IF NOT EXISTS idx_admin_sessions_admin ON admin_sessions (admin_id);
