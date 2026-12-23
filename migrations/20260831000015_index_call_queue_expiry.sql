-- no-transaction
CREATE INDEX CONCURRENTLY idx_call_queue_expiry
    ON call_queue_entries (expires_at, store_id, position, id) WHERE status = 'queued';
