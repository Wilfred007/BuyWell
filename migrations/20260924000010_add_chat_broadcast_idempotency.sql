SET lock_timeout = '5s';

CREATE TABLE chat_broadcast_idempotency (
    actor_id            UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    idempotency_key     UUID NOT NULL,
    store_id            UUID NOT NULL REFERENCES stores(id) ON DELETE RESTRICT,
    request_fingerprint TEXT NOT NULL,
    status              TEXT NOT NULL DEFAULT 'in_progress',
    response_body       JSONB,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (actor_id, idempotency_key),
    CONSTRAINT chat_broadcast_idempotency_status_check
        CHECK (status IN ('in_progress', 'succeeded')),
    CONSTRAINT chat_broadcast_idempotency_response_check
        CHECK ((status = 'succeeded') = (response_body IS NOT NULL))
);
