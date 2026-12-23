-- Store call waiting persists the questionnaire subset represented by
-- CallQueueRequest; request images belong to call_sessions/routing, not this aggregate.
SET lock_timeout = '5s';

CREATE TABLE call_queue_entries (
    id                      UUID PRIMARY KEY,
    store_id                UUID NOT NULL REFERENCES stores(id),
    caller_id               UUID NOT NULL REFERENCES users(id),
    callee_id               UUID REFERENCES users(id),
    intent_type             TEXT NOT NULL,
    request_description     TEXT NOT NULL,
    urgency_level           TEXT NOT NULL,
    is_one_time             BOOLEAN NOT NULL,
    location_type           TEXT,
    frequency_type          TEXT NOT NULL,
    position                INTEGER NOT NULL,
    channel_id              TEXT,
    status                  TEXT NOT NULL,
    created_at              TIMESTAMPTZ NOT NULL,
    expires_at              TIMESTAMPTZ NOT NULL,
    connected_at            TIMESTAMPTZ,
    updated_at              TIMESTAMPTZ NOT NULL,
    CONSTRAINT call_queue_intent_check CHECK (intent_type IN ('browsing_inquiry', 'ready_to_buy', 'enquiry')),
    CONSTRAINT call_queue_urgency_check CHECK (urgency_level IN ('very_urgent', 'somewhat_urgent', 'not_urgent')),
    CONSTRAINT call_queue_location_check CHECK (location_type IS NULL OR location_type IN ('home', 'office', 'other')),
    CONSTRAINT call_queue_frequency_check CHECK (frequency_type IN ('once', 'occasionally', 'very_often')),
    CONSTRAINT call_queue_position_check CHECK (position > 0),
    CONSTRAINT call_queue_status_check CHECK (status IN ('queued', 'connecting', 'connected', 'cancelled', 'expired')),
    CONSTRAINT call_queue_time_check CHECK (expires_at > created_at AND updated_at >= created_at),
    CONSTRAINT call_queue_lifecycle_shape_check CHECK (
        (status IN ('queued', 'cancelled', 'expired') AND callee_id IS NULL
            AND channel_id IS NULL AND connected_at IS NULL)
        OR (status = 'connecting' AND callee_id IS NOT NULL
            AND channel_id IS NOT NULL AND connected_at IS NULL)
        OR (status = 'connected' AND callee_id IS NOT NULL
            AND channel_id IS NOT NULL AND connected_at IS NOT NULL)
    )
);
