-- Same class of bug as 20260824130000_fix_routing_sessions_timestamptz.sql,
-- different table: vendor_queue.ring_started_at/ring_ended_at/created_at/
-- updated_at were created as plain TIMESTAMP (20260715000002_create_vendor_
-- queue.sql), but VendorQueueEntry has always modeled them as
-- DateTime<Utc>. get_next_vendor() reads the row through a dynamic
-- sqlx::query_as (not the query_as! macro), so the mismatch skipped
-- compile-time checking and only surfaces at runtime — confirmed live:
-- "Failed to ring next vendor: ... mismatched types ... TIMESTAMPTZ ...
-- TIMESTAMP" right after a routing session activates, for every keyword/
-- category call. timeout_expires_at was already TIMESTAMPTZ (added
-- separately in 20260715000003) and is untouched here.
SET lock_timeout = '5s';

ALTER TABLE vendor_queue
    ALTER COLUMN ring_started_at TYPE TIMESTAMPTZ USING ring_started_at AT TIME ZONE 'UTC',
    ALTER COLUMN ring_ended_at TYPE TIMESTAMPTZ USING ring_ended_at AT TIME ZONE 'UTC',
    ALTER COLUMN created_at TYPE TIMESTAMPTZ USING created_at AT TIME ZONE 'UTC',
    ALTER COLUMN updated_at TYPE TIMESTAMPTZ USING updated_at AT TIME ZONE 'UTC';
