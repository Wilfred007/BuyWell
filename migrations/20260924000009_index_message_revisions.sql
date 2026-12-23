-- no-transaction
CREATE INDEX CONCURRENTLY message_revisions_message_idx
    ON message_revisions (message_id, id);
