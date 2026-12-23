-- Rotating refresh tokens for identity slice B. token_hash is the raw
-- HMAC-SHA256 digest (bytea), never the token. consumed_at marks rotation;
-- replaced_by chains the rotation for audit and reuse detection. The UNIQUE
-- token_hash is the authentication lookup. ON DELETE CASCADE from sessions is
-- allowed (non-financial). No money.
SET lock_timeout = '5s';

CREATE TABLE IF NOT EXISTS refresh_tokens (
    id           UUID PRIMARY KEY,
    session_id   UUID NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    token_hash   BYTEA NOT NULL UNIQUE,
    created_at   TIMESTAMPTZ NOT NULL,
    expires_at   TIMESTAMPTZ NOT NULL,
    consumed_at  TIMESTAMPTZ,
    replaced_by  UUID REFERENCES refresh_tokens(id)
);

CREATE INDEX IF NOT EXISTS idx_refresh_tokens_session ON refresh_tokens (session_id);
