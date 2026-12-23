-- no-transaction
CREATE INDEX CONCURRENTLY idx_vendor_queue_due
    ON call_vendor_queue (timeout_expires_at, position, id)
    WHERE status IN ('RINGING', 'REVIEWING') AND timeout_expires_at IS NOT NULL;
