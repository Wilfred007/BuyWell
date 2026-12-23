SET lock_timeout = '5s';

CREATE TABLE payment_requests (
    id UUID PRIMARY KEY,
    requester_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    payer_id UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    amount NUMERIC(20,4) NOT NULL CHECK (amount > 0),
    currency CHAR(3) NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'approved', 'declined', 'cancelled')),
    note VARCHAR(4096),
    idempotency_key UUID NOT NULL,
    request_fingerprint TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    CONSTRAINT payment_requests_distinct_users CHECK (requester_id <> payer_id),
    CONSTRAINT payment_requests_requester_key_unique
        UNIQUE (requester_id, idempotency_key)
);

CREATE TABLE chat_payment_request_messages (
    payment_request_id UUID PRIMARY KEY
        REFERENCES payment_requests(id) ON DELETE RESTRICT,
    message_id UUID NOT NULL UNIQUE REFERENCES messages(id) ON DELETE RESTRICT
);
