-- Keyword/Category chat request tables

-- This table tracks a customer's keyword or store-category based chat request.
-- It is independent of a specific store until a vendor accepts the request.
CREATE TABLE IF NOT EXISTS keyword_category_chat_requests (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id),
    keyword_id UUID REFERENCES keywords(id),
    store_category_id INTEGER,
    initial_message_text TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'assigned', 'expired', 'cancelled')),
    assigned_store_id UUID REFERENCES stores(id),
    -- Optional link to a concrete chat conversation once a vendor has accepted
    conversation_id UUID REFERENCES conversations(id),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_requests_user
    ON keyword_category_chat_requests (user_id, created_at DESC);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_requests_status_expires
    ON keyword_category_chat_requests (status, expires_at);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_requests_keyword
    ON keyword_category_chat_requests (keyword_id);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_requests_store_category
    ON keyword_category_chat_requests (store_category_id);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_requests_assigned_store
    ON keyword_category_chat_requests (assigned_store_id);


-- This table stores the top-N vendor candidates that were notified for
-- a given keyword/category chat request, along with their ranking score.
CREATE TABLE IF NOT EXISTS keyword_category_chat_request_targets (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    request_id UUID NOT NULL REFERENCES keyword_category_chat_requests(id) ON DELETE CASCADE,
    store_id UUID NOT NULL REFERENCES stores(id),
    score DOUBLE PRECISION NOT NULL,
    notified_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    response_status TEXT NOT NULL DEFAULT 'pending' CHECK (response_status IN ('pending', 'accepted', 'expired')),
    responded_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_request_targets_request
    ON keyword_category_chat_request_targets (request_id);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_request_targets_store
    ON keyword_category_chat_request_targets (store_id);

CREATE INDEX IF NOT EXISTS idx_keyword_category_chat_request_targets_status
    ON keyword_category_chat_request_targets (response_status);

