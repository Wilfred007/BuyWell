-- Vendor price quotes for a service, addressed to one customer. Legacy keyed
-- this by (cart_item_id, customer_id, store_id) — the new commerce schema has
-- no persisted cart item for a quote to attach to (a cart here is an
-- unaddressed wish list that doesn't carry services), so this is keyed by
-- (service_id, customer_user_id) instead: one active price per customer per
-- service.
SET lock_timeout = '5s';

CREATE TABLE service_quotes (
    id                 UUID PRIMARY KEY,
    service_id         UUID NOT NULL REFERENCES services(id) ON DELETE CASCADE,
    store_id           UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    vendor_user_id     UUID NOT NULL REFERENCES users(id),
    customer_user_id   UUID NOT NULL REFERENCES users(id),
    quoted_price       NUMERIC(20,4) NOT NULL CHECK (quoted_price > 0),
    expires_at         TIMESTAMPTZ NOT NULL,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (service_id, customer_user_id)
);

-- Backs `ServiceQuoteRepository::list_active_for_customer`'s
-- `WHERE customer_user_id = $1 AND expires_at > $2 ORDER BY updated_at DESC`.
CREATE INDEX idx_service_quotes_customer_expires ON service_quotes (customer_user_id, expires_at);
