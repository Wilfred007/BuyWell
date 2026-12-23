-- Calls are one row per recipient for fan-out and one row for every other
-- dispatch kind. Provider tokens are deliberately not durable call state.
SET lock_timeout = '5s';

CREATE TABLE call_sessions (
    id                      UUID PRIMARY KEY,
    caller_id               UUID NOT NULL REFERENCES users(id),
    dispatch_kind           TEXT NOT NULL,
    callee_user_id          UUID REFERENCES users(id),
    store_id                UUID REFERENCES stores(id),
    category_id             INTEGER,
    keyword_id              UUID REFERENCES keywords(id),
    dispatch_queue          JSONB,
    current_attempt_index   INTEGER,
    call_type               TEXT NOT NULL,
    channel_id              TEXT NOT NULL,
    status                  TEXT NOT NULL,
    intent_type             TEXT,
    request_description     TEXT,
    urgency_level           TEXT,
    is_one_time             BOOLEAN,
    location_type           TEXT,
    frequency_type          TEXT,
    request_images          TEXT[],
    accepted_at             TIMESTAMPTZ,
    declined_at             TIMESTAMPTZ,
    decline_reason          TEXT,
    other_reason            TEXT,
    ended_at                TIMESTAMPTZ,
    ended_by                UUID REFERENCES users(id),
    duration_seconds        INTEGER,
    terminal_reason         TEXT,
    created_at              TIMESTAMPTZ NOT NULL,
    CONSTRAINT calls_dispatch_kind_check CHECK (
        (dispatch_kind = 'direct' AND callee_user_id IS NOT NULL AND store_id IS NULL
            AND category_id IS NULL AND keyword_id IS NULL AND dispatch_queue IS NULL
            AND current_attempt_index IS NULL)
        OR (dispatch_kind = 'store_fanout' AND callee_user_id IS NOT NULL AND store_id IS NOT NULL
            AND category_id IS NULL AND keyword_id IS NULL AND dispatch_queue IS NULL
            AND current_attempt_index IS NULL)
        OR (dispatch_kind = 'bulk' AND callee_user_id IS NULL AND store_id IS NULL
            AND ((category_id IS NOT NULL) <> (keyword_id IS NOT NULL))
            AND dispatch_queue IS NOT NULL AND current_attempt_index >= 0)
        OR (dispatch_kind = 'routed' AND callee_user_id IS NULL AND store_id IS NULL
            AND category_id IS NULL AND keyword_id IS NULL AND dispatch_queue IS NULL
            AND current_attempt_index IS NULL)
    ),
    CONSTRAINT calls_call_type_check CHECK (call_type IN ('audio', 'video')),
    CONSTRAINT calls_status_check CHECK (status IN ('ringing', 'accepted', 'declined', 'missed', 'ended')),
    CONSTRAINT calls_questionnaire_shape_check CHECK (
        (intent_type IS NULL AND request_description IS NULL AND urgency_level IS NULL
            AND is_one_time IS NULL AND location_type IS NULL AND frequency_type IS NULL
            AND request_images IS NULL)
        OR (intent_type IN ('browsing_inquiry', 'ready_to_buy', 'enquiry')
            AND request_description IS NOT NULL
            AND urgency_level IN ('very_urgent', 'somewhat_urgent', 'not_urgent')
            AND is_one_time IS NOT NULL
            AND (location_type IS NULL OR location_type IN ('home', 'office', 'other'))
            AND frequency_type IN ('once', 'occasionally', 'very_often')
            AND request_images IS NOT NULL)
    ),
    CONSTRAINT calls_duration_check CHECK (duration_seconds IS NULL OR duration_seconds >= 0),
    CONSTRAINT calls_terminal_reason_check CHECK (
        terminal_reason IS NULL OR terminal_reason IN (
            'all_declined', 'all_timed_out', 'no_vendors_available', 'mixed', 'cancelled', 'accepted'
        )
    ),
    CONSTRAINT calls_lifecycle_shape_check CHECK (
        (status = 'ringing' AND accepted_at IS NULL AND declined_at IS NULL AND ended_at IS NULL
            AND ended_by IS NULL AND duration_seconds IS NULL AND terminal_reason IS NULL)
        OR (status = 'accepted' AND accepted_at IS NOT NULL AND declined_at IS NULL
            AND ended_at IS NULL AND ended_by IS NULL AND duration_seconds IS NULL
            AND terminal_reason IS NULL)
        OR (status = 'declined' AND accepted_at IS NULL AND declined_at IS NOT NULL
            AND ended_at IS NULL AND ended_by IS NULL AND duration_seconds IS NULL
            AND terminal_reason IS NULL)
        OR (status = 'missed' AND accepted_at IS NULL AND declined_at IS NULL
            AND ended_at IS NOT NULL AND ended_by IS NULL AND duration_seconds IS NULL
            AND terminal_reason IS DISTINCT FROM 'accepted')
        OR (status = 'ended' AND accepted_at IS NOT NULL AND declined_at IS NULL
            AND ended_at IS NOT NULL AND ended_by IS NOT NULL AND terminal_reason IS NULL
            AND ended_at >= accepted_at)
    )
);
