-- no-transaction
CREATE INDEX CONCURRENTLY idx_call_queue_caller ON call_queue_entries (caller_id, created_at DESC, id);
