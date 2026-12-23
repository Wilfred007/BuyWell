-- Candidate previews exist before a channel or questionnaire is confirmed.
SET lock_timeout = '5s';

CREATE TABLE call_routing_sessions (
    id                          UUID PRIMARY KEY,
    customer_id                 UUID NOT NULL REFERENCES users(id),
    channel_id                  TEXT UNIQUE,
    batch_id                    UUID NOT NULL UNIQUE,
    target_kind                 TEXT NOT NULL,
    category_id                 INTEGER,
    keyword_id                  UUID REFERENCES keywords(id),
    status                      TEXT NOT NULL,
    current_vendor_position     INTEGER NOT NULL DEFAULT 0,
    intent_type                 TEXT,
    request_description         TEXT,
    urgency_level               TEXT,
    is_one_time                 BOOLEAN,
    location_type               TEXT,
    frequency_type              TEXT,
    request_images              TEXT[],
    revision                    INTEGER NOT NULL DEFAULT 1,
    questionnaire_revision      INTEGER NOT NULL DEFAULT 1,
    accepted_attempt_id         UUID,
    terminal_reason             TEXT,
    call_type                   TEXT NOT NULL,
    expires_at                  TIMESTAMPTZ NOT NULL,
    created_at                  TIMESTAMPTZ NOT NULL,
    updated_at                  TIMESTAMPTZ NOT NULL,
    finished_at                 TIMESTAMPTZ,
    CONSTRAINT routing_sessions_target_check CHECK (
        (target_kind = 'category' AND category_id IS NOT NULL AND keyword_id IS NULL)
        OR (target_kind = 'keyword' AND category_id IS NULL AND keyword_id IS NOT NULL)
    ),
    CONSTRAINT routing_sessions_status_check CHECK (
        status IN ('PREVIEWED', 'RINGING', 'REVIEWING', 'CONNECTED', 'CANCELLED', 'FINISHED', 'EXHAUSTED')
    ),
    CONSTRAINT routing_sessions_call_type_check CHECK (call_type IN ('audio', 'video')),
    CONSTRAINT routing_sessions_position_check CHECK (current_vendor_position >= 0),
    CONSTRAINT routing_sessions_revision_check CHECK (revision > 0 AND questionnaire_revision > 0),
    CONSTRAINT routing_sessions_time_check CHECK (expires_at >= created_at AND updated_at >= created_at),
    CONSTRAINT routing_sessions_questionnaire_shape_check CHECK (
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
    CONSTRAINT routing_sessions_terminal_reason_check CHECK (
        terminal_reason IS NULL OR terminal_reason IN (
            'all_declined', 'all_timed_out', 'no_vendors_available', 'mixed', 'cancelled', 'accepted'
        )
    ),
    CONSTRAINT routing_sessions_lifecycle_shape_check CHECK (
        (status = 'PREVIEWED' AND channel_id IS NULL AND intent_type IS NULL
            AND accepted_attempt_id IS NULL AND terminal_reason IS NULL AND finished_at IS NULL)
        OR (status IN ('RINGING', 'REVIEWING') AND channel_id IS NOT NULL AND intent_type IS NOT NULL
            AND accepted_attempt_id IS NULL AND terminal_reason IS NULL AND finished_at IS NULL)
        OR (status = 'CONNECTED' AND channel_id IS NOT NULL AND intent_type IS NOT NULL
            AND accepted_attempt_id IS NOT NULL AND terminal_reason = 'accepted' AND finished_at IS NOT NULL)
        OR (status IN ('CANCELLED', 'FINISHED', 'EXHAUSTED')
            AND accepted_attempt_id IS NULL AND terminal_reason IS NOT NULL
            AND terminal_reason <> 'accepted' AND finished_at IS NOT NULL)
    )
);
