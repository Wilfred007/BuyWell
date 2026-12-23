-- Routing sessions own stable, client-facing attempt IDs directly; there is
-- no second legacy-style internal UUID for the same row.
SET lock_timeout = '5s';

CREATE TABLE call_vendor_queue (
    id                      UUID PRIMARY KEY,
    routing_session_id      UUID NOT NULL REFERENCES call_routing_sessions(id) ON DELETE CASCADE,
    store_id                UUID NOT NULL REFERENCES stores(id),
    position                INTEGER NOT NULL,
    status                  TEXT NOT NULL,
    rating_score            NUMERIC,
    distance_km             NUMERIC,
    response_rate           NUMERIC,
    ring_started_at         TIMESTAMPTZ,
    ring_ended_at           TIMESTAMPTZ,
    timeout_expires_at      TIMESTAMPTZ,
    snapshot_name           TEXT,
    snapshot_image_url      TEXT,
    accepted_by_user_id     UUID REFERENCES users(id),
    reason                  TEXT,
    CONSTRAINT vendor_queue_position_unique UNIQUE (routing_session_id, position),
    CONSTRAINT vendor_queue_store_unique UNIQUE (routing_session_id, store_id),
    CONSTRAINT vendor_queue_position_check CHECK (position >= 0),
    CONSTRAINT vendor_queue_status_check CHECK (
        status IN ('PENDING', 'RINGING', 'REVIEWING', 'REJECTED', 'ACCEPTED', 'TIMEOUT', 'SKIPPED')
    ),
    CONSTRAINT vendor_queue_lifecycle_shape_check CHECK (
        (status = 'PENDING' AND ring_started_at IS NULL AND ring_ended_at IS NULL
            AND timeout_expires_at IS NULL AND accepted_by_user_id IS NULL AND reason IS NULL)
        OR (status IN ('RINGING', 'REVIEWING') AND ring_started_at IS NOT NULL
            AND ring_ended_at IS NULL AND timeout_expires_at > ring_started_at
            AND accepted_by_user_id IS NULL AND reason IS NULL)
        OR (status = 'ACCEPTED' AND ring_started_at IS NOT NULL AND ring_ended_at >= ring_started_at
            AND timeout_expires_at IS NULL AND accepted_by_user_id IS NOT NULL AND reason IS NULL)
        OR (status = 'REJECTED' AND ring_started_at IS NOT NULL AND ring_ended_at >= ring_started_at
            AND timeout_expires_at IS NULL AND accepted_by_user_id IS NULL)
        OR (status = 'TIMEOUT' AND ring_started_at IS NOT NULL AND ring_ended_at >= ring_started_at
            AND timeout_expires_at IS NULL AND accepted_by_user_id IS NULL AND reason IS NULL)
        OR (status = 'SKIPPED' AND ring_started_at IS NULL AND ring_ended_at IS NOT NULL
            AND timeout_expires_at IS NULL AND accepted_by_user_id IS NULL)
    )
);

ALTER TABLE call_routing_sessions
    ADD CONSTRAINT routing_sessions_accepted_attempt_fk
    FOREIGN KEY (accepted_attempt_id) REFERENCES call_vendor_queue(id);
