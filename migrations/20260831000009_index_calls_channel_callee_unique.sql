-- no-transaction
CREATE UNIQUE INDEX CONCURRENTLY idx_calls_channel_callee_unique
    ON call_sessions (channel_id, callee_user_id) WHERE callee_user_id IS NOT NULL;
