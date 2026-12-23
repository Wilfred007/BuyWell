-- Commerce: carts and orders (Phase 11 slice 2 — Order/Cart/Escrow). The
-- ledger side (escrow account, Purchase/EscrowRelease/Reversal transactions)
-- already exists via the 20260809* wallet migrations; this adds only the
-- order/cart tables that reference it.
--
-- order_status is plain TEXT, matching stores/products' own convention from
-- the prior commerce migration (store_type/status/role), not a native
-- Postgres enum -- see that migration's note.
SET lock_timeout = '5s';

CREATE TABLE carts (
    id             UUID PRIMARY KEY,
    buyer_user_id  UUID NOT NULL UNIQUE REFERENCES users(id),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE cart_items (
    cart_id     UUID NOT NULL REFERENCES carts(id) ON DELETE CASCADE,
    product_id  UUID NOT NULL REFERENCES products(id),
    quantity    INTEGER NOT NULL CHECK (quantity > 0),
    PRIMARY KEY (cart_id, product_id)
);

CREATE TABLE orders (
    id                     UUID PRIMARY KEY,
    buyer_user_id          UUID NOT NULL REFERENCES users(id),
    store_id               UUID NOT NULL REFERENCES stores(id),
    status                 TEXT NOT NULL DEFAULT 'placed',
    fee_amount             NUMERIC(20,4) NOT NULL,
    ledger_transaction_id  UUID NOT NULL REFERENCES ledger_transactions(id),
    created_at             TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at             TIMESTAMPTZ NOT NULL DEFAULT now()
);
-- No ON DELETE CASCADE from users on orders -- financial
-- records survive user erasure by policy, same as everywhere else in this
-- schema.

CREATE INDEX idx_orders_buyer_user_id ON orders (buyer_user_id);
CREATE INDEX idx_orders_store_id ON orders (store_id);

CREATE TABLE order_items (
    id             UUID PRIMARY KEY,
    order_id       UUID NOT NULL REFERENCES orders(id) ON DELETE CASCADE,
    product_id     UUID NOT NULL REFERENCES products(id),
    product_name   TEXT NOT NULL,          -- snapshot, not a join to products
    unit_price     NUMERIC(20,4) NOT NULL, -- snapshot
    quantity       INTEGER NOT NULL CHECK (quantity > 0)
);
-- order_items cascades from orders, not from users -- deleting an order
-- (never done by this slice; orders are append-only) would take its lines
-- with it, but nothing here ever deletes an order row.

CREATE INDEX idx_order_items_order_id ON order_items (order_id);
