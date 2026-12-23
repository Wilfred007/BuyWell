-- no-transaction
CREATE INDEX CONCURRENTLY idx_call_queue_active_store
    ON call_queue_entries (store_id, position, id) WHERE status = 'queued';
