-- no-transaction
CREATE INDEX CONCURRENTLY conversation_read_state_user_idx
    ON conversation_read_state (user_id, read_at DESC);
