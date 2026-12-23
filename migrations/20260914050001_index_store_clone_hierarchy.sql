-- no-transaction
CREATE INDEX CONCURRENTLY idx_stores_master_created
    ON stores (master_store_id, created_at DESC, id)
    WHERE master_store_id IS NOT NULL;
