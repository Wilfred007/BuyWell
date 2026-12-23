-- Rotating refresh tokens for admin sessions — the parallel twin of
-- `refresh_tokens`, FK to admin_sessions instead of sessions. token_hash is the
-- raw HMAC-SHA256 digest (bytea), never the token. consumed_at marks rotation;
-- replaced_by chains the rotation for audit and reuse detection (rotation lands
-- in a later admin slice; Adm-c only inserts the first token). CASCADE from
-- admin_sessions is non-financial. No money columns.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS admin_refresh_tokens (
    id           UUID PRIMARY KEY,
    session_id   UUID NOT NULL REFERENCES admin_sessions(id) ON DELETE CASCADE,
    token_hash   BYTEA NOT NULL UNIQUE,
    created_at   TIMESTAMPTZ NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    consumed_at  TIMESTAMPTZ,
    replaced_by  UUID REFERENCES admin_refresh_tokens(id)
);

CREATE INDEX IF NOT EXISTS idx_admin_refresh_tokens_session
    ON admin_refresh_tokens (session_id);
