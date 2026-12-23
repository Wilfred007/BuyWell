-- no-transaction
CREATE INDEX CONCURRENTLY idx_orders_completed_created_store
    ON orders (created_at DESC, store_id, buyer_user_id)
    WHERE status = 'completed';
