-- Channel-scoped participant presence for the new calls state machine.
SET lock_timeout = '5s';

CREATE TABLE call_session_participants (
    id          UUID PRIMARY KEY,
    channel_id  TEXT NOT NULL,
    user_id     UUID NOT NULL REFERENCES users(id),
    joined_at   TIMESTAMPTZ NOT NULL,
    left_at     TIMESTAMPTZ,
    status      TEXT NOT NULL,
    updated_at  TIMESTAMPTZ NOT NULL,
    CONSTRAINT call_session_participants_channel_user_unique UNIQUE (channel_id, user_id),
    CONSTRAINT call_session_participants_status_check CHECK (status IN ('connected', 'disconnected')),
    CONSTRAINT call_session_participants_interval_check CHECK (
        (status = 'connected' AND left_at IS NULL)
        OR (status = 'disconnected' AND left_at IS NOT NULL AND left_at >= joined_at)
    )
);
