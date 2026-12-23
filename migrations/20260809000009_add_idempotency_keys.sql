-- Idempotency keys: the application-level guard on every money-mutating
-- endpoint.
--
-- The four cases P7-04 implements against: the INSERT wins (`Started`), the row
-- exists and is `in_progress` (`InProgress`), `succeeded` (replay the cached
-- response), or `failed`. A reused key whose `request_fingerprint` differs is an
-- `IdempotencyConflict`, not a replay — the fingerprint is what tells them apart.
SET lock_timeout = '5s';

CREATE TABLE idempotency_keys (
    id                  UUID PRIMARY KEY,
    user_id             UUID NOT NULL REFERENCES users (id) ON DELETE RESTRICT,
    idempotency_key     TEXT NOT NULL,
    -- SHA-256 hex of the canonicalised request. Never the request body itself:
 -- these rows sit on payment routes.
    request_fingerprint TEXT NOT NULL,
    status              idempotency_status NOT NULL,
    -- The cached response, replayed verbatim on a duplicate request.
    response_status     SMALLINT,
    response_body       JSONB,
    created_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    -- Set by the caller to `created_at + 24h`; swept by a later job.
    expires_at          TIMESTAMPTZ NOT NULL,

    -- A response exists exactly when the request succeeded, so an in-flight or
    -- failed row can never be replayed as if it were a result.
    CONSTRAINT idempotency_keys_response_matches_status
        CHECK ((status = 'succeeded') = (response_status IS NOT NULL)),

    CONSTRAINT idempotency_keys_unique_per_user
        UNIQUE (user_id, idempotency_key)
);

-- The sweeper's index.
CREATE INDEX idempotency_keys_expires_at ON idempotency_keys (expires_at);
