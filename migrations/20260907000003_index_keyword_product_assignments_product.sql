-- no-transaction
CREATE INDEX CONCURRENTLY idx_keyword_product_assignments_product
    ON keyword_product_assignments (product_id, keyword_id);
