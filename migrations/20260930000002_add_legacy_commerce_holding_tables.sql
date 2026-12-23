SET lock_timeout = '5s';

-- Holding tables for legacy commerce data that has no home in the new schema
-- yet. Same rules as 20260930000001: nothing in the application reads these,
-- they exist so the legacy values survive the cutover verbatim.
--
-- legacy_orders: the new `orders` table requires a ledger_transaction_id and
-- the new escrow model is ledger-backed. Legacy orders were paid through
-- Paystack with no ledger entry, so importing them as real orders would mean
-- inventing ledger transactions. That is a money decision, not a copy. They are
-- held here until the order/escrow history question is settled.
--
-- Money is NUMERIC(20,4) plus the exact legacy float text (`*_raw`).

CREATE TABLE legacy_orders (
    id                  UUID PRIMARY KEY,
    checkout_id         UUID NOT NULL,
    user_id             UUID NOT NULL REFERENCES users(id) ON DELETE RESTRICT,
    store_id            UUID NOT NULL,
    store_name          TEXT NOT NULL,
    store_image         TEXT,
    delivery_address    TEXT NOT NULL,
    additional_notes    TEXT,
    currency            TEXT NOT NULL,
    total_amount        NUMERIC(20,4) NOT NULL,
    total_amount_raw    TEXT NOT NULL,
    status              TEXT NOT NULL,
    paystack_reference  TEXT,
    escrow_release_type TEXT,
    escrow_release_date TIMESTAMPTZ,
    paid_at             TIMESTAMPTZ,
    created_at          TIMESTAMPTZ NOT NULL,
    updated_at          TIMESTAMPTZ NOT NULL,
    imported_at         TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX legacy_orders_user_id_idx ON legacy_orders (user_id);

-- product_id / service_id are the LEGACY integer ids, kept as-is; the derived
-- uuid of the imported product/service is `md5('legacy_product:' || id)::uuid`
-- (resp. `legacy_service:`).
CREATE TABLE legacy_order_items (
    id                UUID PRIMARY KEY,
    order_id          UUID NOT NULL REFERENCES legacy_orders(id) ON DELETE CASCADE,
    legacy_product_id INTEGER,
    legacy_service_id INTEGER,
    product_name      TEXT NOT NULL,
    price             NUMERIC(20,4) NOT NULL,
    price_raw         TEXT NOT NULL,
    quantity          INTEGER NOT NULL,
    line_total        NUMERIC(20,4) NOT NULL,
    line_total_raw    TEXT NOT NULL,
    metadata          JSONB,
    created_at        TIMESTAMPTZ NOT NULL,
    imported_at       TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE TABLE legacy_order_status_history (
    id          UUID PRIMARY KEY,
    order_id    UUID NOT NULL REFERENCES legacy_orders(id) ON DELETE CASCADE,
    status      TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL,
    imported_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- The new `services` table carries one `price_amount`. Legacy services had a
-- pricing type (fixed_price / hourly / range) with base, min and max prices.
-- The import collapses to one price; the original shape is kept here so the
-- pricing model can be rebuilt without going back to the legacy database.
CREATE TABLE legacy_service_pricing (
    service_id   UUID PRIMARY KEY REFERENCES services(id) ON DELETE CASCADE,
    pricing_type TEXT NOT NULL,
    base_price   NUMERIC(20,4),
    min_price    NUMERIC(20,4),
    max_price    NUMERIC(20,4),
    imported_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Legacy hourly services with no price at all (base NULL, min 0) are quote-on-
-- request services. The new `services.price_amount` must be > 0 and inventing a
-- placeholder price would put a false number in front of buyers, so these are
-- held here whole instead of imported. `id` is the uuid the service WOULD have
-- had (md5('legacy_service:' || legacy id)::uuid).
CREATE TABLE legacy_unpriced_services (
    id              UUID PRIMARY KEY,
    store_id        UUID NOT NULL,
    name            TEXT NOT NULL,
    description     TEXT,
    category_name   TEXT,
    pricing_type    TEXT NOT NULL,
    status          TEXT NOT NULL,
    approval_status TEXT NOT NULL,
    created_at      TIMESTAMPTZ NOT NULL,
    updated_at      TIMESTAMPTZ NOT NULL,
    imported_at     TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
