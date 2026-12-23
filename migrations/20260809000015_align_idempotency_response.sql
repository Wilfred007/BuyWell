-- Align `idempotency_keys` with what the port actually stores.
--
-- `IdempotencyStore::succeed` takes a `CachedResponse` and nothing else: the
-- response is opaque to the domain, and any status code the client needs is
-- inside it. O2's `response_status SMALLINT` had no source, and its CHECK tied
-- the succeeded state to that column — so a correct `succeed` call would have
-- violated it.
--
-- The invariant that matters is unchanged and now enforceable: a row is
-- `succeeded` exactly when there is a response to replay.
SET lock_timeout = '5s';

ALTER TABLE idempotency_keys
    DROP CONSTRAINT idempotency_keys_response_matches_status;

ALTER TABLE idempotency_keys DROP COLUMN response_status;

ALTER TABLE idempotency_keys
    ADD CONSTRAINT idempotency_keys_response_matches_status
    CHECK ((status = 'succeeded') = (response_body IS NOT NULL));
