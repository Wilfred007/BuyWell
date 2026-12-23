-- no-transaction
CREATE INDEX CONCURRENTLY idx_routing_sessions_status
    ON call_routing_sessions (status, updated_at, id);
