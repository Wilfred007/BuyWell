-- no-transaction
-- CONCURRENTLY builds cannot share a migration file with any other
-- statement: sqlx sends a file's SQL as one simple-query message, and
-- Postgres implicitly wraps 2+ statements in that message in a transaction
-- block regardless of the no-transaction opt-out — which CONCURRENTLY then
-- rejects. lock_timeout is also skipped here for the same reason; it is not
-- needed for a CONCURRENTLY build, which does not hold a long-lived lock.
CREATE INDEX CONCURRENTLY idx_calls_channel_id ON call_sessions (channel_id, id);
