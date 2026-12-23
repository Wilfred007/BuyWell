-- no-transaction
CREATE INDEX CONCURRENTLY idx_services_store_created
    ON services (store_id, created_at DESC, id);
