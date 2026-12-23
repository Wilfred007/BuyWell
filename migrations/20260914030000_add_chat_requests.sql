SET lock_timeout = '5s';

CREATE TABLE chat_requests (
    id                UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id           UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    keyword_id        UUID REFERENCES keywords(id) ON DELETE CASCADE,
    category_id       UUID REFERENCES store_categories(id) ON DELETE CASCADE,
    status            TEXT NOT NULL DEFAULT 'pending',
    assigned_store_id UUID REFERENCES stores(id) ON DELETE SET NULL,
    conversation_id   UUID REFERENCES conversations(id) ON DELETE SET NULL,
    expires_at        TIMESTAMPTZ NOT NULL,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at        TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chat_requests_exactly_one_selector CHECK (
        (keyword_id IS NOT NULL AND category_id IS NULL)
        OR (keyword_id IS NULL AND category_id IS NOT NULL)
    )
);

CREATE INDEX idx_chat_requests_user_pending
    ON chat_requests (user_id, keyword_id, category_id)
    WHERE status = 'pending';

CREATE TABLE chat_request_targets (
    id              UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    request_id      UUID NOT NULL REFERENCES chat_requests(id) ON DELETE CASCADE,
    store_id        UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    score           NUMERIC(20,4) NOT NULL DEFAULT 0,
    response_status TEXT NOT NULL DEFAULT 'pending',
    notified_at     TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    responded_at    TIMESTAMPTZ,
    UNIQUE (request_id, store_id)
);

CREATE INDEX idx_chat_request_targets_store_pending
    ON chat_request_targets (store_id)
    WHERE response_status = 'pending';

CREATE TABLE chat_request_messages (
    id          UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    request_id  UUID NOT NULL REFERENCES chat_requests(id) ON DELETE CASCADE,
    message_text TEXT NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_chat_request_messages_request
    ON chat_request_messages (request_id, created_at ASC);

COMMENT ON TABLE chat_requests IS 'A customer broadcasting a first message to candidate vendors for a keyword or store category, before any conversation exists. Mirrors legacy''s keyword_category_chat_requests, minus the dead Cancelled status and the denormalized initial_message_text (chat_request_messages is the single source of truth).';
COMMENT ON TABLE chat_request_targets IS 'One notified candidate store per chat request and its response. score is meaningful only for keyword-sourced targets (ranked via the shared BulkCandidateRanker); category-sourced targets carry 0, never a fabricated relevance number.';
COMMENT ON TABLE chat_request_messages IS 'Pre-conversation messages on a chat request, sent before any vendor has accepted.';
