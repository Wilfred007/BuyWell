SET lock_timeout = '5s';

CREATE TABLE location_sharing_sessions (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id   UUID REFERENCES conversations(id) ON DELETE SET NULL,
    sharer_id         UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    recipient_id      UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    status            TEXT NOT NULL DEFAULT 'active',
    started_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    ended_at          TIMESTAMPTZ,
    expires_at        TIMESTAMPTZ,
    CHECK (sharer_id != recipient_id)
);

-- The live sessions a user's dashboard/active-sessions read scans for,
-- either as sharer or recipient.
CREATE INDEX idx_location_sessions_sharer_active
    ON location_sharing_sessions (sharer_id)
    WHERE status = 'active';

CREATE INDEX idx_location_sessions_recipient_active
    ON location_sharing_sessions (recipient_id)
    WHERE status = 'active';

-- Coordinates themselves are never persisted here — they live only in
-- Redis with a TTL (see `LocationUpdateStore`), matching legacy's privacy
-- design of keeping no persistent location history.
COMMENT ON TABLE location_sharing_sessions IS 'Session state for live location sharing between two users. Coordinates live only in Redis, never here.';
