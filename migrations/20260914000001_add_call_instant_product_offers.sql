-- Instant-product offers presented during a call. Named distinctly from
-- chat's own instant_product_offers table (20260910000001) - independently
-- built, incompatible schemas, same original name.
SET lock_timeout = '5s';

CREATE TABLE call_instant_product_offers (
    id UUID PRIMARY KEY,
    message_id UUID NOT NULL UNIQUE,
    context_kind TEXT NOT NULL CHECK (context_kind IN ('call', 'conversation')),
    context_id UUID NOT NULL,
    store_id UUID NOT NULL REFERENCES stores(id),
    product_id UUID NOT NULL REFERENCES products(id),
    sender_id UUID NOT NULL REFERENCES users(id),
    recipient_id UUID NOT NULL REFERENCES users(id),
    status TEXT NOT NULL CHECK (status IN ('pending', 'accepted', 'declined')),
    response_note TEXT,
    responded_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL,
    CONSTRAINT call_instant_product_offer_distinct_users CHECK (sender_id <> recipient_id),
    CONSTRAINT call_instant_product_offer_response_shape CHECK (
        (status = 'pending' AND responded_at IS NULL)
        OR (status <> 'pending' AND responded_at IS NOT NULL)
    )
);

CREATE INDEX call_instant_product_offers_context_idx
    ON call_instant_product_offers (context_kind, context_id, created_at DESC);
