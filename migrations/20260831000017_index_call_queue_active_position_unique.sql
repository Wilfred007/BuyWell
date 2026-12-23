-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY idx_call_queue_active_position_unique
    ON call_queue_entries (store_id, position) WHERE status = 'queued';
