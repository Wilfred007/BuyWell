-- no-transaction
CREATE INDEX CONCURRENTLY idx_keyword_store_assignments_store
    ON keyword_store_assignments (store_id, keyword_id);
