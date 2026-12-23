-- Reconcile the O2 schema with the O1 ports.
--
-- Three disagreements, found by reading the ports against the shipped tables.
-- All fixed forward; nothing already applied is edited.
--
-- These tables have never been deployed anywhere but a development database and
-- are empty, so the type change and the NOT NULL addition below cannot rewrite
-- customer data. That is stated rather than assumed because it is the only
-- reason this shape of migration is safe.
SET lock_timeout = '5s';

-- 1. `IdempotencyStore::begin` takes an endpoint. Two requests to different
--    endpoints that reuse a key are a conflict, not a shared claim, so the
--    endpoint must be stored to be compared. Uniqueness stays on
--    (user_id, idempotency_key): the key is the client's promise, and reusing
--    it elsewhere is the client's mistake to be told about.
ALTER TABLE idempotency_keys ADD COLUMN endpoint TEXT NOT NULL DEFAULT '';
ALTER TABLE idempotency_keys ALTER COLUMN endpoint DROP DEFAULT;

-- 2. `IdempotencyKey` is a UUID newtype in `common`, not free text. Storing it
--    as TEXT would let a malformed key reach the database and only fail on read.
ALTER TABLE idempotency_keys
    ALTER COLUMN idempotency_key TYPE UUID USING idempotency_key::uuid;

ALTER TABLE ledger_transactions
    ALTER COLUMN idempotency_key TYPE UUID USING idempotency_key::uuid;

-- 3. `OutboxMessage` carries a `kind` and its documentation names the `kind`
--    column. Renaming now is free: no adapter reads this table yet.
ALTER TABLE outbox RENAME COLUMN topic TO kind;
