-- routing_sessions.created_at/updated_at/finished_at were created as plain
-- TIMESTAMP (see 20260715000001_create_routing_sessions.sql), but the Rust
-- model (RoutingSession) has always declared them as DateTime<Utc>, i.e. it
-- expects TIMESTAMPTZ. get_session_by_batch_id() reads the row through a
-- dynamic sqlx::query_as (not the query_as! macro), which skips compile-time
-- type checking, so the mismatch never surfaced until runtime — every batch
-- keyword/category call fails immediately with a decode error and never
-- rings anyone. All existing values are already wall-clock UTC (every write
-- site uses NOW() under a UTC-configured connection), so USING is a plain
-- reinterpretation, not a conversion.
SET lock_timeout = '5s';

ALTER TABLE routing_sessions
    ALTER COLUMN created_at TYPE TIMESTAMPTZ USING created_at AT TIME ZONE 'UTC',
    ALTER COLUMN updated_at TYPE TIMESTAMPTZ USING updated_at AT TIME ZONE 'UTC',
    ALTER COLUMN finished_at TYPE TIMESTAMPTZ USING finished_at AT TIME ZONE 'UTC';
