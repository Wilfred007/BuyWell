-- no-transaction
CREATE INDEX CONCURRENTLY idx_vendor_queue_store_id ON call_vendor_queue (store_id, id);
