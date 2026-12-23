SET lock_timeout = '5s';

CREATE TABLE instant_product_offers (
    id                    UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id       UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    store_id              UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    created_by_user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    product_name          VARCHAR(200) NOT NULL,
    description           TEXT,
    price_amount          NUMERIC(20,4) NOT NULL,
    status                TEXT NOT NULL DEFAULT 'pending',
    responded_at          TIMESTAMPTZ,
    response_note         TEXT,
    saved_product_id      UUID REFERENCES products(id) ON DELETE SET NULL,
    order_id              UUID REFERENCES orders(id) ON DELETE SET NULL,
    conversion_value      NUMERIC(20,4),
    converted_at          TIMESTAMPTZ,
    expires_at            TIMESTAMPTZ NOT NULL,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_instant_product_offers_conversation
    ON instant_product_offers (conversation_id);

CREATE INDEX idx_instant_product_offers_store
    ON instant_product_offers (store_id);

CREATE TABLE instant_service_offers (
    id                    UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    conversation_id       UUID NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    store_id              UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    created_by_user_id    UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    service_name          VARCHAR(200) NOT NULL,
    description           TEXT,
    price_amount          NUMERIC(20,4) NOT NULL,
    status                TEXT NOT NULL DEFAULT 'pending',
    responded_at          TIMESTAMPTZ,
    response_note         TEXT,
    expires_at            TIMESTAMPTZ NOT NULL,
    created_at            TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at            TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_instant_service_offers_conversation
    ON instant_service_offers (conversation_id);

CREATE INDEX idx_instant_service_offers_store
    ON instant_service_offers (store_id);

COMMENT ON TABLE instant_product_offers IS 'One-off product offers sent in chat, tracked through response and optional conversion into a sale. Not wrapped in a messages row - this rebuild''s Message entity is plain text only.';
COMMENT ON TABLE instant_service_offers IS 'One-off service offers sent in chat, tracked through response. No conversion tracking - legacy never built that surface for services either.';
