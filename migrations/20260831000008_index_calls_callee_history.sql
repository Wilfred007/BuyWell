-- no-transaction
CREATE INDEX CONCURRENTLY idx_calls_callee_history ON call_sessions (callee_user_id, created_at DESC, id)
    WHERE callee_user_id IS NOT NULL;
