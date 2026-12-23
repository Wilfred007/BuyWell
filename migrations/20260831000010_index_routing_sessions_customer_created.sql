-- no-transaction
CREATE INDEX CONCURRENTLY idx_routing_sessions_customer_created
    ON call_routing_sessions (customer_id, created_at DESC, id);
