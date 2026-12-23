SET lock_timeout = '5s';

-- One row per order status transition, so an order can show the transitions
-- it actually went through instead of only where it is now. Written by the
-- same transaction that writes the status (OrderTx::create_order and
-- OrderTx::update_order_status), never by anything else.
--
-- Append-only, like ledger_entries: a correction is a new row. order_id has no
-- ON DELETE CASCADE because orders are financial records that outlive users
-- and are never deleted.
CREATE TABLE order_status_history (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    order_id    UUID NOT NULL REFERENCES orders(id),
    status      TEXT NOT NULL,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX idx_order_status_history_order_id
    ON order_status_history (order_id, occurred_at);

-- Backfill from what the orders table can still tell us: every order was
-- placed at created_at, and one that is no longer 'placed' reached its current
-- status at updated_at. The transitions of orders that changed status before
-- this table existed can't be recovered any more precisely than that.
INSERT INTO order_status_history (order_id, status, occurred_at)
SELECT id, 'placed', created_at FROM orders;

INSERT INTO order_status_history (order_id, status, occurred_at)
SELECT id, status, updated_at FROM orders WHERE status <> 'placed';
