-- no-transaction
CREATE INDEX CONCURRENTLY idx_calls_caller_history ON call_sessions (caller_id, created_at DESC, id);
