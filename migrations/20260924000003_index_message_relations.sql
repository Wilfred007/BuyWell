-- no-transaction
-- `messages` is already populated. Build relation indexes without blocking
-- ordinary chat writes during rollout.
CREATE INDEX CONCURRENTLY idx_messages_reply_to
    ON messages (reply_to_message_id)
    WHERE reply_to_message_id IS NOT NULL;
