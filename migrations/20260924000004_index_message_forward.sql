-- no-transaction
-- One concurrent statement per migration: PostgreSQL implicitly wraps a
-- multi-statement raw SQL script even when SQLx's migration transaction is
-- disabled.
CREATE INDEX CONCURRENTLY idx_messages_forwarded_from
    ON messages (forwarded_from_message_id)
    WHERE forwarded_from_message_id IS NOT NULL;
