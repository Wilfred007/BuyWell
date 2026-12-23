-- no-transaction
CREATE INDEX CONCURRENTLY idx_services_category_active_created
    ON services (category_id, is_active, created_at DESC, id);
